//! What a hook means: a request read as one event.
//!
//! The cases of `EventProtocolTests` on the Swift side that are about the event, under the same
//! names, with the ones `BackgroundWorkTests`, `RateLimitTests`, `SessionLifecycleTests` and
//! `AgentFoldersTests` hold about it and about the text beside it.
//!
//! Many of the Swift cases go on to feed the event to the state engine and look at the row.
//! That half is not here: the engine is not ported, and what the reducer makes of an event is
//! in `reducer.rs`. Those cases are marked "the event only".

mod support;

use std::fs;
use std::path::PathBuf;

use agent_watch_core::text::{
    MAXIMUM_BACKGROUND_TASK_COUNT, MAXIMUM_SESSION_TITLE_LENGTH, MAXIMUM_SHORT_FIELD_LENGTH,
    sanitized_description, sanitized_folder_label, sanitized_text,
};
use agent_watch_core::{
    ActivityKind, AgentSource, BackgroundWorkKind, EventEnvelope, EventKind,
    EventNormalizationError, HookCaptureError, HookIngressError, HookIngressRequest, JsonValue,
    Moment, RequestFacts, SessionDescription, SessionMode, UserInputRequestKind,
    label_for_raw_identifier, normalize, normalize_request,
};
use support::{moment, seconds};

fn start() -> Moment {
    moment(2_000)
}

fn payload(json: &str) -> JsonValue {
    serde_json::from_str(json).unwrap()
}

fn session_only() -> JsonValue {
    payload(r#"{"session_id": "id_session"}"#)
}

/// The event a redacted payload reports, with nothing said beside it.
fn event(source: AgentSource, declared_event: &str, payload: &JsonValue) -> EventEnvelope {
    try_event(source, declared_event, payload).unwrap()
}

fn try_event(
    source: AgentSource,
    declared_event: &str,
    payload: &JsonValue,
) -> Result<EventEnvelope, EventNormalizationError> {
    normalize(
        source,
        declared_event,
        payload,
        start(),
        RequestFacts::default(),
    )
}

/// The event a request reports once it has crossed to the app.
fn received(declared_event: &str, json: &str) -> EventEnvelope {
    normalize_request(
        &HookIngressRequest::new(AgentSource::Claude, declared_event, payload(json)),
        start(),
    )
    .unwrap()
}

fn fixture(name: &str) -> Vec<HookIngressRequest> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/HookPayloads")
        .join(format!("{name}.jsonl"));
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| HookIngressRequest::from_message(line.as_bytes()).unwrap())
        .collect()
}

// MARK: - EventProtocolTests

/// What each tool name arrives as — through the redaction, not around it: the redaction
/// replaces any name outside its allowlist before the normalizer sees it.
#[test]
fn what_kind_of_work_each_tool_name_arrives_as() {
    let kind_of = |tool_name: &str| {
        received(
            "PreToolUse",
            &format!(
                r#"{{"session_id": "session", "tool_use_id": "tool", "tool_name": "{tool_name}"}}"#
            ),
        )
        .activity_kind
    };

    assert_eq!(kind_of("Bash"), Some(ActivityKind::Shell));
    assert_eq!(kind_of("Read"), Some(ActivityKind::Tool));
    // A call to the subagent tool is an ordinary tool call however it arrives — the subagent
    // itself comes from its own start. Here it also happens to be unnameable, like every MCP
    // tool.
    assert_eq!(kind_of("Agent"), Some(ActivityKind::Tool));
    assert_eq!(
        kind_of("mcp__claude_ai_Atlassian__getJiraIssue"),
        Some(ActivityKind::Tool)
    );
}

/// The identifier that tells a subagent's call from the main thread's, end to end.
///
/// Through the request rather than the normalizer directly, because the identifier is hashed
/// on the way in — twice, once by the sender and once by the app — and what this is about is
/// that the two hooks still agree afterwards.
#[test]
fn a_subagents_calls_name_the_subagent_they_belong_to() {
    let subagent_started = received(
        "SubagentStart",
        r#"{"session_id": "session", "agent_id": "agent-a"}"#,
    );
    let its_call = received(
        "PreToolUse",
        r#"{"session_id": "session", "agent_id": "agent-a", "tool_use_id": "tool",
            "tool_name": "Bash"}"#,
    );
    let main_thread_call = received(
        "PreToolUse",
        r#"{"session_id": "session", "tool_use_id": "tool", "tool_name": "Bash"}"#,
    );

    assert!(its_call.agent_id.is_some());
    assert_eq!(
        its_call.agent_id, subagent_started.activity_id,
        "a call made inside a subagent names the very activity that subagent is"
    );
    assert_eq!(
        main_thread_call.agent_id, None,
        "the main thread's hooks carry no agent of their own"
    );
}

/// A subagent's start reports the subagent's own identifier, which is also what its activity
/// is identified by — so read blindly it would come out as its own parent.
#[test]
fn the_subagent_activity_is_not_its_own_parent() {
    let started = received(
        "SubagentStart",
        r#"{"session_id": "session", "agent_id": "agent-a"}"#,
    );

    assert_eq!(started.agent_id, None);
}

/// The event only: what the row makes of each is the engine's.
#[test]
fn claude_fixture_normalizes_each_lifecycle_transition() {
    let events: Vec<_> = fixture("claude-basic-lifecycle")
        .iter()
        .map(|request| normalize_request(request, start()).unwrap())
        .collect();

    assert!(
        events
            .iter()
            .all(|event| event.source == AgentSource::Claude)
    );
    assert_eq!(
        events.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            EventKind::SessionStarted,
            EventKind::TurnStarted,
            EventKind::ActivityStarted,
            EventKind::ActivityCompleted,
            EventKind::TurnCompleted,
        ]
    );
    assert_eq!(events[0].mode, None, "a start that states no mode");
    assert_eq!(events[1].mode, Some(SessionMode::Standard));
    assert_eq!(events[2].activity_id, events[3].activity_id);
}

/// The event only.
#[test]
fn codex_fixture_normalizes_each_lifecycle_transition() {
    let events: Vec<_> = fixture("codex-basic-lifecycle")
        .iter()
        .map(|request| normalize_request(request, start()).unwrap())
        .collect();

    assert!(
        events
            .iter()
            .all(|event| event.source == AgentSource::Codex)
    );
    assert_eq!(
        events.iter().map(|event| event.kind).collect::<Vec<_>>(),
        [
            EventKind::SessionStarted,
            EventKind::TurnStarted,
            EventKind::ActivityStarted,
            EventKind::ActivityCompleted,
            EventKind::TurnCompleted,
        ]
    );
    assert_eq!(events[2].activity_kind, Some(ActivityKind::Shell));
}

#[test]
fn pre_tool_use_maps_bash_to_shell_activity() {
    let request = &fixture("codex-basic-lifecycle")[2];
    let event = event(request.source, &request.declared_event, &request.payload);

    assert_eq!(event.kind, EventKind::ActivityStarted);
    assert_eq!(event.activity_kind, Some(ActivityKind::Shell));
}

/// The event only.
#[test]
fn plan_permission_mode_maps_to_plan_mode() {
    let event = event(
        AgentSource::Claude,
        "UserPromptSubmit",
        &payload(r#"{"session_id": "id_session", "permission_mode": "plan"}"#),
    );

    assert_eq!(event.kind, EventKind::TurnStarted);
    assert_eq!(event.mode, Some(SessionMode::Plan));
}

#[test]
fn permission_request_maps_to_user_input_required() {
    let event = event(AgentSource::Claude, "PermissionRequest", &session_only());

    assert_eq!(event.kind, EventKind::UserInputRequired);
    assert_eq!(
        event.user_input_request_kind,
        Some(UserInputRequestKind::Approval)
    );
}

#[test]
fn ask_user_question_maps_to_user_input_required() {
    let event = event(
        AgentSource::Claude,
        "PreToolUse",
        &payload(
            r#"{"session_id": "id_session", "tool_use_id": "id_question",
                "tool_name": "AskUserQuestion"}"#,
        ),
    );

    assert_eq!(event.kind, EventKind::UserInputRequired);
    assert_eq!(
        event.user_input_request_kind,
        Some(UserInputRequestKind::Selection)
    );
    assert_eq!(event.activity_id.as_deref(), Some("id_question"));
}

/// One fixed identifier for the question, as for compaction: a form question names no agent
/// and carries no identifier of its own.
#[test]
fn an_mcp_servers_question_is_a_wait_for_the_person_and_its_result_ends_it() {
    let asked = event(AgentSource::Claude, "Elicitation", &session_only());
    let answered = event(AgentSource::Claude, "ElicitationResult", &session_only());

    assert_eq!(asked.kind, EventKind::UserInputRequired);
    assert_eq!(
        asked.user_input_request_kind,
        Some(UserInputRequestKind::Elicitation)
    );
    assert_eq!(asked.agent_id, None);
    assert_eq!(answered.kind, EventKind::ActivityCompleted);
    assert!(asked.activity_id.is_some());
    assert_eq!(
        answered.activity_id, asked.activity_id,
        "the answer ends this question and nothing else"
    );
}

/// Codex offers neither hook; a sender claiming otherwise is refused.
#[test]
fn only_claude_is_heard_on_an_mcp_servers_question() {
    for name in ["Elicitation", "ElicitationResult"] {
        assert_eq!(
            try_event(AgentSource::Codex, name, &session_only()),
            Err(EventNormalizationError::UnsupportedEvent {
                source: AgentSource::Codex,
                name: name.to_owned(),
            }),
        );
    }
}

#[test]
fn subagent_hooks_track_the_agent_as_an_activity() {
    let hook = payload(r#"{"session_id": "id_session", "agent_id": "id_subagent"}"#);

    let started = event(AgentSource::Claude, "SubagentStart", &hook);
    let stopped = event(AgentSource::Claude, "SubagentStop", &hook);

    assert_eq!(started.kind, EventKind::ActivityStarted);
    assert_eq!(started.activity_kind, Some(ActivityKind::Subagent));
    // The one call that may still be running after its turn ends.
    assert!(started.activity_outlives_turn);
    assert!(!started.activity_outlives_its_call);
    assert_eq!(stopped.kind, EventKind::ActivityCompleted);
    assert_eq!(started.activity_id.as_deref(), Some("id_subagent"));
    assert_eq!(started.activity_id, stopped.activity_id);
}

/// A success is only one of the ways a call ends. Listening for it alone left a refused or
/// failed call open forever, which the widget then reported as work in flight.
///
/// Success and failure are separate kinds because they mean different things about what the
/// call left behind: a successful background shell is still running, a refused one never
/// started.
#[test]
fn every_reported_ending_of_a_tool_call_is_recognised() {
    let call =
        payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Agent"}"#);

    for (declared_event, kind) in [
        ("PostToolUse", EventKind::ActivityCompleted),
        ("PostToolUseFailure", EventKind::ActivityFailed),
        ("PermissionDenied", EventKind::ActivityFailed),
    ] {
        let event = event(AgentSource::Claude, declared_event, &call);

        assert_eq!(event.kind, kind, "{declared_event}");
        assert_eq!(
            event.activity_id.as_deref(),
            Some("id_call"),
            "{declared_event}"
        );
    }
}

/// A background shell is its own kind of work, and the end of its call is not the end of the
/// command. The event only.
#[test]
fn a_background_shell_is_shown_as_background_work_and_outlives_its_own_call() {
    let started = normalize(
        AgentSource::Claude,
        "PreToolUse",
        &payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Bash"}"#),
        start(),
        RequestFacts {
            tool_runs_in_background: Some(true),
            ..RequestFacts::default()
        },
    )
    .unwrap();

    assert_eq!(started.activity_kind, Some(ActivityKind::BackgroundTask));
    assert!(started.activity_outlives_its_call);
    assert!(
        started.activity_outlives_turn,
        "the command keeps running after the turn ends"
    );
}

#[test]
fn a_shell_the_agent_waits_for_stays_an_ordinary_shell() {
    let started = normalize(
        AgentSource::Claude,
        "PreToolUse",
        &payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Bash"}"#),
        start(),
        RequestFacts {
            tool_runs_in_background: Some(false),
            ..RequestFacts::default()
        },
    )
    .unwrap();

    assert_eq!(started.activity_kind, Some(ActivityKind::Shell));
    assert!(!started.activity_outlives_its_call);
    assert!(!started.activity_outlives_turn);
}

/// The flag is lifted out of any tool's input, and means something for a shell alone: no
/// other tool this app can name runs on after its call returns.
#[test]
fn only_a_shell_is_sent_to_the_background() {
    let started = normalize(
        AgentSource::Claude,
        "PreToolUse",
        &payload(r#"{"session_id": "id_session", "tool_use_id": "id_call", "tool_name": "Read"}"#),
        start(),
        RequestFacts {
            tool_runs_in_background: Some(true),
            ..RequestFacts::default()
        },
    )
    .unwrap();

    assert_eq!(started.activity_kind, Some(ActivityKind::Tool));
    assert!(!started.activity_outlives_its_call);
    assert!(!started.activity_outlives_turn);
}

/// The event only.
#[test]
fn a_turn_ending_in_an_error_is_not_a_turn_that_completed() {
    let failed = event(AgentSource::Claude, "StopFailure", &session_only());

    assert_eq!(failed.kind, EventKind::TurnFailed);
}

/// Codex reports an interruption outright. The event only.
#[test]
fn an_interrupted_codex_turn_stops_everything_and_settles_idle() {
    let interrupted = event(AgentSource::Codex, "Interrupt", &session_only());

    assert_eq!(interrupted.kind, EventKind::TurnInterrupted);
}

/// Compaction is why a session can go quiet for a while without waiting on anything, so it is
/// work of its own. The pair shares one identifier, which is what lets the second close the
/// first. The event only.
#[test]
fn compaction_is_shown_as_work_and_ends_with_its_own_event() {
    let started = event(AgentSource::Claude, "PreCompact", &session_only());
    let finished = event(AgentSource::Claude, "PostCompact", &session_only());

    assert_eq!(started.kind, EventKind::ActivityStarted);
    assert_eq!(started.activity_kind, Some(ActivityKind::Compaction));
    assert!(
        !started.activity_outlives_turn,
        "a compaction that never reports its end is cleared by the turn"
    );
    assert_eq!(finished.kind, EventKind::ActivityCompleted);
    assert!(started.activity_id.is_some());
    assert_eq!(started.activity_id, finished.activity_id);
}

/// A copy's hooks name the session it continues, and the event carries that name on every
/// one of them rather than on the start alone: the app may not have been running when the
/// copy started.
#[test]
fn a_fork_names_the_session_it_continues() {
    let fork = payload(r#"{"session_id": "id_fork", "forked_from_session_id": "id_original"}"#);

    for name in ["SessionStart", "UserPromptSubmit", "Stop"] {
        assert_eq!(
            event(AgentSource::Claude, name, &fork)
                .forked_from_session_id
                .as_deref(),
            Some("id_original"),
            "{name}"
        );
    }

    let plain = event(AgentSource::Claude, "SessionStart", &session_only());
    assert_eq!(plain.forked_from_session_id, None);
}

/// The documented mark of a copy is the word `fork` on its start. Only a start says it; the
/// word means nothing elsewhere.
#[test]
fn a_start_says_whether_the_session_is_a_copy() {
    let copy = event(
        AgentSource::Claude,
        "SessionStart",
        &payload(r#"{"session_id": "id_fork", "source": "fork"}"#),
    );
    assert!(copy.started_as_copy);

    let fresh = event(
        AgentSource::Claude,
        "SessionStart",
        &payload(r#"{"session_id": "id_session", "source": "startup"}"#),
    );
    assert!(!fresh.started_as_copy);

    let turn = event(
        AgentSource::Claude,
        "UserPromptSubmit",
        &payload(r#"{"session_id": "id_fork", "source": "fork"}"#),
    );
    assert!(!turn.started_as_copy);
}

#[test]
fn ingress_request_is_redacted_before_normalization() {
    let event = received(
        "PreToolUse",
        r#"{"session_id": "session-secret", "tool_use_id": "tool-secret", "tool_name": "Bash",
            "tool_input": {"command": "cat .env"}}"#,
    );

    assert_eq!(event.kind, EventKind::ActivityStarted);
    assert_eq!(event.activity_kind, Some(ActivityKind::Shell));
    assert!(event.session_id.starts_with("id_"), "{}", event.session_id);
    assert_ne!(event.session_id, "session-secret");
    assert_ne!(event.activity_id.as_deref(), Some("tool-secret"));
}

/// The label a row is known by is the raw identifier hashed twice: once by the sender, once
/// more by the app, which trusts no sender to have done it.
#[test]
fn a_request_a_sender_redacted_is_redacted_again() {
    let sent = agent_watch_core::RedactedRequest::make(
        AgentSource::Claude,
        "Stop",
        &payload(r#"{"session_id": "session-secret"}"#),
        agent_watch_core::SessionFacts::default(),
    )
    .unwrap();

    let event = normalize_request(sent.request(), start()).unwrap();

    assert_eq!(event.session_id, label_for_raw_identifier("session-secret"));
}

/// The event only.
#[test]
fn ingress_keeps_declared_claude_process_identity_outside_redacted_payload() {
    let mut request = HookIngressRequest::new(
        AgentSource::Claude,
        "UserPromptSubmit",
        payload(r#"{"session_id": "session-secret", "prompt": "private prompt"}"#),
    );
    request.agent_process_id = Some(4_242);

    let event = normalize_request(&request, start()).unwrap();

    assert_eq!(event.agent_process_id, Some(4_242));
}

#[test]
fn the_ingress_refuses_status_line_requests_from_older_senders() {
    let request = HookIngressRequest::from_message(
        br#"{"schemaVersion":1,"source":"claude","declaredEvent":"StatusLine","payload":{"session_id":"id_session","context_total_input_tokens":85000,"context_used_percentage":42.5}}"#,
    )
    .unwrap();

    assert_eq!(
        normalize_request(&request, start()),
        Err(HookIngressError::Capture(
            HookCaptureError::UnsupportedDeclaredEvent
        ))
    );
}

/// A refusal has to be sayable out loud, and the only interesting part of it — the event name
/// — arrives over a channel any process on this machine can write to. So the line is built
/// where the sanitiser already lives, and stays one line whatever was sent.
///
/// In the Swift package this case is declared inside a fixture's type rather than the test
/// class, where nothing runs it.
#[test]
fn a_refusal_can_be_logged_without_carrying_whatever_arrived() {
    let hostile = EventNormalizationError::UnsupportedEvent {
        source: AgentSource::Claude,
        name: format!("Pre\nToolUse\u{202E}{}", "x".repeat(500)),
    };
    let line = hostile.safe_description();

    assert!(!line.contains('\n'), "one refusal is one line");
    assert!(
        !line.contains('\u{202E}'),
        "nothing that can make the rest read backwards"
    );
    assert!(line.chars().count() <= 120, "{line}");
    assert!(line.starts_with("claude sent \"Pre ToolUse x"), "{line}");

    // The three reasons read differently, because which one it is decides what to do.
    let unnamed = EventNormalizationError::UnsupportedEvent {
        source: AgentSource::Codex,
        name: "\n".to_owned(),
    };
    assert_eq!(
        unnamed.safe_description(),
        "codex sent an event with no name, which this app does not handle"
    );
    assert_ne!(
        EventNormalizationError::MissingSessionId.safe_description(),
        EventNormalizationError::MissingActivityId.safe_description()
    );
}

// MARK: - BackgroundWorkTests

fn stop_reporting(work: Vec<BackgroundWorkKind>) -> EventEnvelope {
    normalize(
        AgentSource::Claude,
        "Stop",
        &session_only(),
        start(),
        RequestFacts {
            background_work: Some(work),
            ..RequestFacts::default()
        },
    )
    .unwrap()
}

#[test]
fn stop_carries_the_work_the_turn_left_running() {
    let event = stop_reporting(vec![BackgroundWorkKind::Shell]);

    assert_eq!(event.kind, EventKind::TurnCompleted);
    assert_eq!(event.background_work, Some(vec![BackgroundWorkKind::Shell]));
}

/// Anything running as this user can write to the channel, so a list arriving over it is
/// trusted no further than the text beside it. A session runs a handful of background tasks;
/// a thousand is not a session, it is a payload.
#[test]
fn an_absurdly_long_list_is_capped_rather_than_believed() {
    let event = stop_reporting(vec![BackgroundWorkKind::Shell; 500]);

    assert_eq!(
        event.background_work.map(|work| work.len()),
        Some(MAXIMUM_BACKGROUND_TASK_COUNT)
    );
}

/// Silence is not an answer, and an empty list is one: the difference is carried, not
/// flattened. Only the end of a turn carries the list at all.
#[test]
fn only_the_end_of_a_turn_says_what_is_still_running() {
    assert_eq!(
        event(AgentSource::Claude, "Stop", &session_only()).background_work,
        None
    );
    assert_eq!(stop_reporting(Vec::new()).background_work, Some(Vec::new()));

    let turn = normalize(
        AgentSource::Claude,
        "UserPromptSubmit",
        &session_only(),
        start(),
        RequestFacts {
            background_work: Some(vec![BackgroundWorkKind::Shell]),
            ..RequestFacts::default()
        },
    )
    .unwrap();
    assert_eq!(turn.background_work, None);
}

// MARK: - RateLimitTests

/// The event only.
#[test]
fn rate_limit_arrives_as_inactivity_through_both_redactions() {
    let limited = received(
        "StopFailure",
        r#"{"session_id": "limited-session", "error": "rate_limit"}"#,
    );

    assert_eq!(limited.kind, EventKind::TurnRateLimited);
}

/// The event only.
#[test]
fn other_errors_and_malformed_reasons_remain_failures() {
    for reason in [
        r#""authentication_failed""#,
        r#""server_error""#,
        r#""billing_error""#,
        r#""unknown""#,
        r#""You've hit your limit""#,
        "null",
        "429",
        r#"{"error": "rate_limit"}"#,
    ] {
        let failed = received(
            "StopFailure",
            &format!(r#"{{"session_id": "limited-session", "error": {reason}}}"#),
        );
        assert_eq!(failed.kind, EventKind::TurnFailed, "{reason}");
    }
    assert_eq!(
        received("StopFailure", r#"{"session_id": "limited-session"}"#).kind,
        EventKind::TurnFailed
    );
    assert_eq!(
        event(
            AgentSource::Codex,
            "StopFailure",
            &payload(r#"{"session_id": "id_session", "error": "rate_limit"}"#)
        )
        .kind,
        EventKind::TurnFailed,
        "only Claude names a limit this way"
    );
}

// MARK: - SessionLifecycleTests, the cases about text

#[test]
fn a_title_is_capped_and_stripped_of_control_characters() {
    let cap = MAXIMUM_SESSION_TITLE_LENGTH;
    let length = |text: Option<String>| text.map(|text| text.chars().count());

    assert_eq!(
        sanitized_text(Some("линия\nвторая\tтретья"), cap).as_deref(),
        Some("линия вторая третья")
    );
    assert_eq!(
        length(sanitized_text(Some(&"я".repeat(400)), cap)),
        Some(cap)
    );
    assert_eq!(
        length(sanitized_text(Some(&"я".repeat(cap)), cap)),
        Some(cap)
    );
    assert_eq!(sanitized_text(Some("   "), cap), None);
    assert_eq!(sanitized_text(None, cap), None);
    assert_eq!(sanitized_text(Some("\u{0}\u{1}\u{7}"), cap), None);
}

/// A directory name and a branch name are short by nature, and they get a tighter cap than
/// the title.
#[test]
fn the_other_described_fields_are_capped_and_checked() {
    let sanitized = sanitized_description(Some(&SessionDescription {
        title: Some("Заголовок".to_owned()),
        project_name: Some("п".repeat(200)),
        git_branch: Some("feature/\nветка".to_owned()),
    }))
    .unwrap();

    assert_eq!(
        sanitized.project_name.map(|name| name.chars().count()),
        Some(MAXIMUM_SHORT_FIELD_LENGTH)
    );
    assert_eq!(sanitized.git_branch.as_deref(), Some("feature/ ветка"));
    assert_eq!(
        sanitized_description(Some(&SessionDescription::default())),
        None,
        "nothing known is not a description"
    );
    assert_eq!(sanitized_description(None), None);
}

/// ADR-0001 promises the app never receives a path. This field skips the redaction entirely
/// — it travels beside the payload, not inside it — so the promise is kept here or nowhere.
#[test]
fn a_project_name_that_is_actually_a_path_is_refused() {
    let described = sanitized_description(Some(&SessionDescription {
        title: Some("Заголовок".to_owned()),
        project_name: Some("/Users/name/CommonProjects/agent-watch".to_owned()),
        git_branch: None,
    }))
    .unwrap();

    assert_eq!(described.project_name, None);
    assert_eq!(
        described.title.as_deref(),
        Some("Заголовок"),
        "the rest of the description still stands"
    );
    assert_eq!(
        sanitized_description(Some(&SessionDescription {
            project_name: Some("agent-watch".to_owned()),
            ..SessionDescription::default()
        }))
        .and_then(|described| described.project_name)
        .as_deref(),
        Some("agent-watch")
    );
}

/// A right-to-left override makes a label read backwards, which is the one thing this
/// sanitiser exists to prevent. The zero-width joiner is a format character too and has to
/// survive, or a composed emoji falls apart.
#[test]
fn text_that_would_reverse_its_own_reading_order_is_stripped() {
    let cap = MAXIMUM_SESSION_TITLE_LENGTH;

    assert_eq!(
        sanitized_text(Some("\u{202E}gnp.exe"), cap).as_deref(),
        Some("gnp.exe")
    );
    assert_eq!(
        sanitized_text(Some("a\u{2066}b\u{2069}c"), cap).as_deref(),
        Some("a b c")
    );
    assert_eq!(sanitized_text(Some("👨‍👩‍👧"), cap).as_deref(), Some("👨‍👩‍👧"));
}

/// The request is read by a plain decoder, which rewrites nothing. This asserts the cap on
/// the path bytes actually take.
#[test]
fn a_title_arriving_as_json_is_sanitised_at_the_trust_boundary() {
    let hostile = format!("{}\nвторая строка", "я".repeat(400));
    let mut request = HookIngressRequest::new(
        AgentSource::Claude,
        "SessionStart",
        payload(r#"{"session_id": "id_alpha"}"#),
    );
    request.description = Some(SessionDescription {
        title: Some(hostile.clone()),
        ..SessionDescription::default()
    });
    let decoded = HookIngressRequest::from_message(&request.to_message().unwrap()).unwrap();
    assert_eq!(
        decoded
            .description
            .as_ref()
            .and_then(|description| description.title.as_deref()),
        Some(hostile.as_str()),
        "the decoder is a plain reader and does not rewrite values"
    );

    let title = normalize_request(&decoded, start())
        .unwrap()
        .description
        .and_then(|description| description.title)
        .unwrap();

    assert_eq!(title.chars().count(), 120);
    assert!(!title.contains('\n'));
}

#[test]
fn a_composed_emoji_in_a_title_survives_sanitising() {
    // The zero-width joiner is a format character, not a control character. Stripping it
    // would split one family emoji into three separate people.
    let family = "👨‍👩‍👧";
    let cap = MAXIMUM_SESSION_TITLE_LENGTH;

    assert_eq!(
        sanitized_text(Some(&format!("Ветка {family}")), cap),
        Some(format!("Ветка {family}"))
    );
    assert_eq!(sanitized_text(Some(family), cap).as_deref(), Some(family));
}

// MARK: - AgentFoldersTests, the case about the label that crosses

/// Anything can write to the channel. The field is only compared, but nothing without a
/// label's shape — a path above all — is kept.
#[test]
fn only_a_label_shaped_value_is_kept() {
    let label = "id_0123456789abcdef";

    assert_eq!(sanitized_folder_label(Some(label)), Some(label));
    assert_eq!(
        sanitized_folder_label(Some("/Users/someone/.codex-work")),
        None
    );
    assert_eq!(sanitized_folder_label(Some("ID_0123456789ABCDEF")), None);
    assert_eq!(sanitized_folder_label(Some("id_0123456789ABCDEF")), None);
    assert_eq!(sanitized_folder_label(Some("id_0123456789abcdef0")), None);
    assert_eq!(sanitized_folder_label(Some("id_gggggggggggggggg")), None);
    assert_eq!(sanitized_folder_label(None), None);
}

// MARK: - Not held by a Swift case

/// Where this differs from the Swift app, written down: the cap counts code points, and the
/// app counts what a person sees as one character. So text made of composed characters is
/// cut shorter here than there — and a cut that falls inside one leaves no joiner hanging.
#[test]
fn the_cap_counts_code_points_and_leaves_no_joiner_hanging() {
    let family = "👨‍👩‍👧";
    assert_eq!(family.chars().count(), 5);

    assert_eq!(sanitized_text(Some(family), 5).as_deref(), Some(family));
    assert_eq!(
        sanitized_text(Some(family), 4).as_deref(),
        Some("👨‍👩"),
        "the joiner the cut left at the end is dropped"
    );
    assert_eq!(sanitized_text(Some(family), 3).as_deref(), Some("👨‍👩"));
    assert_eq!(
        sanitized_text(Some("\u{200D}"), 5).as_deref(),
        Some("\u{200D}"),
        "text that was not cut is left as it came"
    );
    assert_eq!(
        sanitized_text(Some("aaaa bbbb"), 5).as_deref(),
        Some("aaaa "),
        "as the app cuts it"
    );
}

/// Every space the app's own rule folds is folded here: runs of any white space become one
/// space, and none is left at either end.
#[test]
fn every_kind_of_white_space_is_folded_into_one_space() {
    assert_eq!(
        sanitized_text(
            Some("\u{00A0}a\u{2003}\u{2028}b\u{0085}\u{3000}c\u{2029}"),
            60
        )
        .as_deref(),
        Some("a b c")
    );
    assert_eq!(
        sanitized_text(Some("a\u{200B}b"), 60).as_deref(),
        Some("a\u{200B}b"),
        "a zero-width space is a format character and stays"
    );
}

#[test]
fn a_payload_that_names_no_session_or_no_call_is_no_event() {
    for no_session in [
        "[]",
        r#""id_session""#,
        "{}",
        r#"{"session_id": 7}"#,
        r#"{"session_id": null}"#,
    ] {
        assert_eq!(
            try_event(AgentSource::Claude, "Stop", &payload(no_session)),
            Err(EventNormalizationError::MissingSessionId),
            "{no_session}"
        );
    }

    for needs_a_call in [
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionDenied",
    ] {
        assert_eq!(
            try_event(AgentSource::Claude, needs_a_call, &session_only()),
            Err(EventNormalizationError::MissingActivityId),
            "{needs_a_call}"
        );
    }
    for needs_an_agent in ["SubagentStart", "SubagentStop"] {
        assert_eq!(
            try_event(AgentSource::Claude, needs_an_agent, &session_only()),
            Err(EventNormalizationError::MissingActivityId),
            "{needs_an_agent}"
        );
    }

    assert_eq!(
        try_event(AgentSource::Claude, "StatusLine", &session_only()),
        Err(EventNormalizationError::UnsupportedEvent {
            source: AgentSource::Claude,
            name: "StatusLine".to_owned(),
        })
    );
    assert_eq!(
        try_event(AgentSource::Claude, "StatusLine", &payload("{}")),
        Err(EventNormalizationError::MissingSessionId),
        "the session is asked for first"
    );
}

/// A subagent is known by the first of three names a hook may give it.
#[test]
fn a_subagent_is_named_by_the_first_identifier_its_hook_carries() {
    let named =
        |json: &str| event(AgentSource::Claude, "SubagentStart", &payload(json)).activity_id;

    assert_eq!(
        named(r#"{"session_id": "s", "agent_id": "a", "subagent_id": "b", "tool_use_id": "c"}"#)
            .as_deref(),
        Some("a")
    );
    assert_eq!(
        named(r#"{"session_id": "s", "subagent_id": "b", "tool_use_id": "c"}"#).as_deref(),
        Some("b")
    );
    assert_eq!(
        named(r#"{"session_id": "s", "tool_use_id": "c"}"#).as_deref(),
        Some("c")
    );
}

/// A mode is said or it is not: any word but `plan` is the ordinary mode, and no word is no
/// mode — never a guess.
#[test]
fn a_mode_is_plan_or_standard_or_not_said() {
    let mode_of = |json: &str| event(AgentSource::Claude, "UserPromptSubmit", &payload(json)).mode;

    assert_eq!(
        mode_of(r#"{"session_id": "s", "permission_mode": "plan"}"#),
        Some(SessionMode::Plan)
    );
    assert_eq!(
        mode_of(r#"{"session_id": "s", "permission_mode": "acceptEdits"}"#),
        Some(SessionMode::Standard)
    );
    assert_eq!(mode_of(r#"{"session_id": "s"}"#), None);
    assert_eq!(
        mode_of(r#"{"session_id": "s", "permission_mode": 1}"#),
        None
    );
}

#[test]
fn a_request_of_another_version_is_refused_before_it_is_read() {
    let mut request = HookIngressRequest::new(AgentSource::Claude, "NotAHook", payload("[]"));
    request.schema_version = 2;

    assert_eq!(
        normalize_request(&request, start()),
        Err(HookIngressError::UnsupportedSchemaVersion(2))
    );

    request.schema_version = HookIngressRequest::CURRENT_SCHEMA_VERSION;
    assert_eq!(
        normalize_request(&request, start()),
        Err(HookIngressError::Capture(
            HookCaptureError::UnsupportedDeclaredEvent
        ))
    );
}

/// What a request says beside its payload reaches the event as it came, and the moment is the
/// one the caller heard it at.
#[test]
fn what_is_said_beside_the_payload_is_carried_through() {
    let mut request = HookIngressRequest::new(
        AgentSource::Codex,
        "Stop",
        payload(r#"{"session_id": "raw-session"}"#),
    );
    request.agent_process_id = Some(77);
    request.client_kind = Some(agent_watch_core::SessionClientKind::Desktop);
    request.background_work = Some(vec![BackgroundWorkKind::Monitor]);
    request.tool_runs_in_background = Some(true);
    let heard_at = start().after(seconds(3));

    let event = normalize_request(&request, heard_at).unwrap();

    assert_eq!(event.schema_version, EventEnvelope::CURRENT_SCHEMA_VERSION);
    assert_eq!(event.source, AgentSource::Codex);
    assert_eq!(event.observed_at, heard_at);
    assert_eq!(event.agent_process_id, Some(77));
    assert_eq!(
        event.client_kind,
        Some(agent_watch_core::SessionClientKind::Desktop)
    );
    assert_eq!(
        event.background_work,
        Some(vec![BackgroundWorkKind::Monitor])
    );
    assert_eq!(event.description, None);
    assert_eq!(
        event.activity_kind, None,
        "a flag about a call says nothing of a turn's end"
    );
}
