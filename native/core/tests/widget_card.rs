//! What a row's hover card says, and the words it is made of.
//!
//! The cases named as in Swift are the card's half of `HUDRowLayoutTests` and the lamp's words
//! from `HUDStatusTextTests`. Two Swift cases are not here: the one about the click, because
//! where a click leads is asked of the system and handed to the card ready, and the lamp's
//! colours and motion, which are the lamp scheme of the settings file. The cases after them
//! exist only here.

mod support;

use std::collections::BTreeMap;

use agent_watch_core::freshness::{self, DEFAULT_QUIET_AFTER, DEFAULT_STALE_AFTER};
use agent_watch_core::widget_card::{
    LampShape, WidgetState, dismiss_hint, hover_card_text, lamp_shape, lamp_word,
    monitoring_fault_summary, monitoring_fault_text, no_name_text, transcript_interval_title,
    transcript_reading_summary,
};
use agent_watch_core::widget_row::{CardResources, NameStyle, RowLayout, RowLayoutChange, RowPart};
use agent_watch_core::widget_text::thread_text;
use agent_watch_core::{
    ActivityKind, AgentSource, AwaitedDialog, BackgroundWorkKind, DiscoveredAgentProcess, Moment,
    MonitoringFault, ResourcePart, ResourceUsage, RowDismissal, SessionActivity, SessionClientKind,
    SessionContextTelemetry, SessionFreshness, SessionMode, SessionPhase, SessionResources,
    SessionSnapshot, SessionThreadKind, UserInputRequestKind,
};
use support::{moment, seconds, session};

const MEGABYTE: u64 = 1 << 20;

fn footprint(megabytes: u64) -> ResourceUsage {
    ResourceUsage {
        footprint: megabytes * MEGABYTE,
        ..ResourceUsage::ZERO
    }
}

const LONG_NAME: &str = "AGENTS.md integration into CLAUDE.md and the widget layout";

fn now() -> Moment {
    moment(5_000)
}

/// `snapshot()` of `HUDRowLayoutTests`: a named Claude session at work in a terminal, last
/// heard twelve seconds ago.
fn snapshot() -> SessionSnapshot {
    let mut session = session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Executing,
        moment(5_000 - 12),
    );
    session.title = Some(LONG_NAME.to_owned());
    session.client_kind = Some(SessionClientKind::Cli);
    session
}

/// `codexSnapshot()` of `HUDRowLayoutTests`.
fn codex_snapshot() -> SessionSnapshot {
    let mut session = session(
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Executing,
        now(),
    );
    session.client_kind = Some(SessionClientKind::Desktop);
    session
}

fn in_phase(phase: SessionPhase) -> SessionSnapshot {
    session(
        AgentSource::Claude,
        SessionMode::Unknown,
        phase,
        moment(3_000),
    )
}

fn waiting_for(kind: Option<UserInputRequestKind>) -> SessionSnapshot {
    let mut session = in_phase(SessionPhase::WaitingForUser);
    session.set_awaited_dialogs(vec![AwaitedDialog {
        agent_id: None,
        activity_id: None,
        kind,
    }]);
    session
}

fn card(session: &SessionSnapshot, at: Moment, layout: &RowLayout) -> String {
    hover_card_text(session, at, layout, None, None)
}

fn standard_card(session: &SessionSnapshot) -> String {
    card(session, now(), &RowLayout::standard())
}

fn first_line(session: &SessionSnapshot, layout: &RowLayout) -> Option<String> {
    card(session, now(), layout)
        .lines()
        .next()
        .map(str::to_owned)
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

// MARK: - HUDRowLayoutTests, the card

#[test]
fn the_hover_card_says_everything_the_row_cannot() {
    let mut session = snapshot();
    session.phase = SessionPhase::WaitingForUser;
    session.set_awaited_dialogs(vec![AwaitedDialog {
        agent_id: None,
        activity_id: None,
        kind: Some(UserInputRequestKind::Approval),
    }]);
    session.project_name = Some("agent-watch".to_owned());
    session.git_branch = Some("main".to_owned());
    session.activities = vec![SessionActivity::new("agent", ActivityKind::Subagent, now())];
    session.context_telemetry = Some(telemetry(333_000, None));

    let text = card(&session, now().after(seconds(90)), &RowLayout::standard());

    assert!(
        text.contains(LONG_NAME),
        "the whole name, whatever the row could show"
    );
    assert!(text.contains("Claude Code · CLI · approval needed"));
    assert!(text.contains("agent-watch · main"));
    assert!(text.contains("Last event 1m ago"));
    assert!(text.contains("waiting on 1 subagent"));
    assert!(text.contains("333k tokens in context"));
}

#[test]
fn the_hover_card_leaves_out_what_it_does_not_know() {
    let mut bare = snapshot();
    bare.client_kind = None;
    bare.project_name = None;
    bare.git_branch = None;

    let text = standard_card(&bare);
    let lines: Vec<&str> = text.lines().collect();

    assert_eq!(
        lines.len(),
        3,
        "name, identity and the elapsed time — nothing else is known"
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with(' ') || line.ends_with(" ·"))
    );
}

#[test]
fn the_hover_card_says_when_it_has_stopped_being_sure() {
    let mut faulted = snapshot();
    faulted.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);

    let text = standard_card(&faulted);

    assert!(text.contains(monitoring_fault_text(MonitoringFault::TranscriptNotFound)));
    assert!(
        !text.to_lowercase().contains("transcriptnotfound"),
        "words, not the name of a symbol"
    );
}

#[test]
fn the_card_names_the_model_for_either_agent() {
    let mut claude = snapshot();
    claude.model_name = Some("claude-opus-5".to_owned());

    let mut codex = codex_snapshot();
    codex.model_name = Some("gpt-5.6-terra".to_owned());
    codex.reasoning_effort = Some("high".to_owned());

    assert!(standard_card(&claude).contains("claude-opus-5"));
    assert!(standard_card(&codex).contains("gpt-5.6-terra · high"));
}

#[test]
fn the_card_says_when_a_row_is_an_agents_own_thread() {
    let mut subagent = codex_snapshot();
    subagent.thread_kind = Some(SessionThreadKind::Subagent);
    subagent.thread_nickname = Some("Darwin".to_owned());

    let mut ordinary = codex_snapshot();
    ordinary.thread_kind = Some(SessionThreadKind::User);

    let mut unnamed = codex_snapshot();
    unnamed.thread_kind = Some(SessionThreadKind::Subagent);

    assert!(standard_card(&subagent).contains("subagent Darwin"));
    assert_eq!(
        thread_text(&ordinary),
        None,
        "a person's own thread is not news"
    );
    assert_eq!(thread_text(&unnamed).as_deref(), Some("subagent"));
}

#[test]
fn every_fault_has_words_and_a_short_form() {
    for fault in MonitoringFault::ALL {
        assert!(
            !monitoring_fault_text(fault).is_empty(),
            "{fault:?} has nothing to say"
        );
        assert!(
            !monitoring_fault_summary(fault).is_empty(),
            "{fault:?} has no short form"
        );
    }
}

#[test]
fn the_transcript_menu_says_which_of_the_four_states_it_is_in() {
    let summaries = [
        transcript_reading_summary(None, false, 0),
        transcript_reading_summary(Some(5.0), false, 0),
        transcript_reading_summary(Some(5.0), true, 0),
        transcript_reading_summary(Some(5.0), true, 2),
    ];

    let distinct: std::collections::BTreeSet<&String> = summaries.iter().collect();
    assert_eq!(distinct.len(), 4, "four states, four answers");
    assert!(summaries[3].contains("2 sessions with a problem"));
    assert!(
        summaries[0].contains("turn"),
        "{} does not say what turning it off costs",
        summaries[0]
    );
}

#[test]
fn the_interval_menu_promises_a_ceiling_rather_than_a_cadence() {
    assert_eq!(transcript_interval_title(None), "Off");
    assert_eq!(
        transcript_interval_title(Some(5.0)),
        "At most every 5 seconds"
    );
}

#[test]
fn the_hover_card_prints_a_percentage_only_when_one_is_known() {
    let mut counted = snapshot();
    counted.context_telemetry = Some(telemetry(333_000, None));
    let mut measured = snapshot();
    measured.context_telemetry = Some(telemetry(85_000, Some(42.5)));

    assert!(standard_card(&counted).contains("333k tokens in context"));
    assert!(!standard_card(&counted).contains('%'));
    assert!(standard_card(&measured).contains("43% of context · 85k tokens in context"));
}

#[test]
fn a_template_without_the_name_takes_it_off_the_card_too() {
    let session = snapshot();

    let shown = standard_card(&session);
    let hidden = card(&session, now(), &without_the_name());

    assert!(shown.contains(LONG_NAME));
    assert!(!hidden.contains(LONG_NAME));
    assert!(
        hidden.contains("Claude Code"),
        "everything else the card knows still stands"
    );
}

#[test]
fn the_card_says_why_a_session_has_no_name() {
    let mut claude = session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now(),
    );
    claude.title = None;
    let mut codex = session(
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now(),
    );
    codex.title = None;
    let discovered = DiscoveredAgentProcess {
        source: AgentSource::Claude,
        process_id: 4_242,
        started_at: now(),
        project_name: Some("agent-watch".to_owned()),
        known_session_label: None,
        client_kind: None,
    }
    .row(0);
    let standard = RowLayout::standard();
    let name_only = RowLayout::standard().changing(RowLayoutChange {
        name_style: Some(NameStyle::Title),
        ..RowLayoutChange::default()
    });

    assert_eq!(
        first_line(&claude, &standard).as_deref(),
        Some(
            "No name yet — Claude Code names a session after a prompt of 10 or more characters; \
             /rename names it now"
        )
    );
    assert_eq!(
        first_line(&codex, &standard).as_deref(),
        Some("No name yet — Codex has not named this thread")
    );
    assert_eq!(
        first_line(&discovered, &standard).as_deref(),
        Some("No name yet — found by its process; the name comes with the session's first event")
    );
    assert_eq!(
        first_line(&claude, &name_only),
        first_line(&claude, &standard),
        "`Name only` draws nothing in the row, so the card is the one place left to say why"
    );
    assert!(
        !card(&claude, now(), &without_the_name()).contains("No name yet"),
        "a template without the name has stopped talking about it"
    );
    assert!(!standard_card(&snapshot()).contains("No name yet"));
}

// MARK: - HUDStatusTextTests, the lamp's words

#[test]
fn every_phase_has_its_own_lamp() {
    let names: std::collections::BTreeSet<&str> = SessionPhase::ALL
        .into_iter()
        .map(|phase| lamp_word(&in_phase(phase)))
        .collect();

    assert_eq!(
        names.len(),
        SessionPhase::ALL.len(),
        "each phase needs wording of its own for the tooltip"
    );
}

#[test]
fn the_tooltip_says_which_kind_of_answer_is_wanted() {
    assert_eq!(
        lamp_word(&waiting_for(Some(UserInputRequestKind::Approval))),
        "approval needed"
    );
    assert_eq!(
        lamp_word(&waiting_for(Some(UserInputRequestKind::Selection))),
        "choice needed"
    );
    assert_eq!(
        lamp_word(&waiting_for(Some(UserInputRequestKind::Elicitation))),
        "input needed"
    );
}

#[test]
fn freshness_says_nothing_about_a_phase_it_stopped_tracking() {
    let stale = in_phase(SessionPhase::Disconnected);

    assert_eq!(
        freshness::evaluate(
            &stale,
            moment(3_000).after(seconds(10_000)),
            DEFAULT_QUIET_AFTER,
            DEFAULT_STALE_AFTER
        ),
        SessionFreshness::Current,
        "this is the inheritance the row must not rely on"
    );
    assert_eq!(lamp_word(&stale), "no signal");
}

// MARK: - Only here

#[test]
fn every_phase_says_the_word_swift_says() {
    let words: Vec<(SessionPhase, &str)> = SessionPhase::ALL
        .into_iter()
        .map(|phase| (phase, lamp_word(&in_phase(phase))))
        .collect();

    assert_eq!(
        words,
        [
            (SessionPhase::Idle, "idle"),
            (SessionPhase::Planning, "planning"),
            (SessionPhase::Executing, "working"),
            (SessionPhase::WaitingForUser, "approval needed"),
            (SessionPhase::WaitingForChildren, "waiting for subtasks"),
            (SessionPhase::Completed, "completed"),
            (SessionPhase::Failed, "failed"),
            (SessionPhase::RateLimited, "limit reached"),
            (SessionPhase::TerminalClosed, "terminal closed"),
            (SessionPhase::Disconnected, "no signal"),
            (SessionPhase::SessionClosed, "session closed"),
        ],
        "a wait that recorded no kind reads as the commonest one"
    );
    assert_eq!(lamp_word(&waiting_for(None)), "approval needed");
}

#[test]
fn the_lamp_is_a_ring_only_for_a_session_that_stopped_speaking() {
    for phase in SessionPhase::ALL {
        let expected = match phase {
            SessionPhase::Disconnected | SessionPhase::SessionClosed => LampShape::Ring,
            SessionPhase::RateLimited => LampShape::Pause,
            _ => LampShape::Disc,
        };
        assert_eq!(lamp_shape(phase), expected, "{phase:?}");
    }
}

#[test]
fn every_fault_says_something_of_its_own() {
    let texts: std::collections::BTreeSet<&str> = MonitoringFault::ALL
        .into_iter()
        .map(monitoring_fault_text)
        .collect();
    let summaries: Vec<&str> = MonitoringFault::ALL
        .into_iter()
        .map(monitoring_fault_summary)
        .collect();

    assert_eq!(texts.len(), MonitoringFault::ALL.len());
    assert_eq!(
        summaries,
        [
            "transcript not found",
            "transcript unreadable",
            "transcript re-synced",
            "unexplained silence"
        ]
    );
    assert_eq!(
        monitoring_fault_text(MonitoringFault::UnexplainedSilence),
        "Says it is working, nothing is running, and nothing has been heard"
    );
}

#[test]
fn the_card_reads_line_by_line_in_swifts_order() {
    let mut session = in_phase(SessionPhase::Completed);
    session.title = Some("Fix the build".to_owned());
    session.client_kind = Some(SessionClientKind::Cli);
    session.model_name = Some("claude-opus-5".to_owned());
    session.project_name = Some("agent-watch".to_owned());
    session.git_branch = Some("main".to_owned());
    session.activities = vec![SessionActivity::new(
        "command",
        ActivityKind::Shell,
        moment(3_000),
    )];
    session.background_work = Some(vec![BackgroundWorkKind::Monitor]);
    session.context_telemetry = Some(telemetry(85_000, Some(42.5)));
    let resources = CardResources::Measured {
        application: None,
        session: SessionResources {
            parts: BTreeMap::from([
                (ResourcePart::Agent, footprint(237)),
                (ResourcePart::Helper("plata-mcp".to_owned()), footprint(238)),
            ]),
            total: ResourceUsage {
                footprint: 482 * MEGABYTE,
                resident: 300 * MEGABYTE,
                ..ResourceUsage::ZERO
            },
            cpu_load: Some(0.25),
            ..SessionResources::new("claude:session-0")
        },
        source: AgentSource::Claude,
    };

    let text = hover_card_text(
        &session,
        moment(3_000).after(seconds(90)),
        &RowLayout::standard(),
        Some("No window to bring forward"),
        Some(&resources),
    );

    assert_eq!(
        text,
        [
            "Fix the build",
            "Claude Code · CLI · completed",
            "claude-opus-5",
            "agent-watch · main",
            "Last event 1m ago",
            "waiting on 1 shell command",
            "still running in the background: 1 monitor",
            "43% of context · 85k tokens in context",
            "Memory 482 MB (300 MB in RAM) · CPU 25%",
            "plata-mcp 238 MB · agent 237 MB",
            "Subagents run inside the agent and count with it",
            "No window to bring forward",
            "× in 28m — the row is kept until then in case the session speaks again",
        ]
        .join("\n")
    );
}

#[test]
fn the_bare_card_is_its_three_lines_and_nothing_after_them() {
    let mut bare = snapshot();
    bare.client_kind = None;

    assert_eq!(
        standard_card(&bare),
        format!("{LONG_NAME}\nClaude Code · working\nLast event 12s ago"),
        "a line with nothing to say is not printed empty, not even at the end"
    );
}

#[test]
fn a_background_session_on_screen_in_a_terminal_is_named_after_the_terminal() {
    let mut background = snapshot();
    background.client_kind = Some(SessionClientKind::Background);
    assert!(standard_card(&background).contains("Claude Code · Background · working"));

    background.viewer_process_id = Some(77);
    assert!(
        standard_card(&background).contains("Claude Code · CLI · working"),
        "the terminal is what a click reaches"
    );
}

#[test]
fn a_fault_stands_after_the_session_and_before_the_click() {
    let mut faulted = snapshot();
    faulted.monitoring_fault = Some(MonitoringFault::UnexplainedSilence);
    let resources = CardResources::NotRead;

    let text = hover_card_text(
        &faulted,
        now(),
        &RowLayout::standard(),
        Some("No window to bring forward"),
        Some(&resources),
    );
    let lines: Vec<&str> = text.lines().collect();

    assert_eq!(
        lines[lines.len() - 3..],
        [
            "Memory and CPU: not read yet",
            "Says it is working, nothing is running, and nothing has been heard",
            "No window to bring forward",
        ],
        "a faulted row can be dismissed at once, so no wait is promised"
    );
}

#[test]
fn only_a_greyed_button_is_explained() {
    let at = moment(3_000).after(seconds(600));
    let now = moment(3_000);

    assert_eq!(
        dismiss_hint(RowDismissal::NotYet { at }, now).as_deref(),
        Some("× in 10m — the row is kept until then in case the session speaks again")
    );
    assert_eq!(dismiss_hint(RowDismissal::Now, now), None);
    assert_eq!(
        dismiss_hint(RowDismissal::NotOffered { until: at }, now),
        None
    );
}

#[test]
fn a_name_of_spaces_is_the_cards_name_and_an_empty_one_is_not() {
    let mut spaces = snapshot();
    spaces.title = Some("  ".to_owned());
    let mut empty = snapshot();
    empty.title = Some(String::new());

    assert_eq!(
        first_line(&spaces, &RowLayout::standard()).as_deref(),
        Some("  ")
    );
    assert_eq!(
        first_line(&empty, &RowLayout::standard()).as_deref(),
        Some(no_name_text(&empty))
    );
}

#[test]
fn an_empty_part_of_the_place_is_kept_as_swift_keeps_it() {
    let mut half = snapshot();
    half.project_name = Some(String::new());
    half.git_branch = Some("main".to_owned());
    let mut empty = snapshot();
    empty.project_name = Some(String::new());

    assert!(
        standard_card(&half).lines().any(|line| line == " · main"),
        "Swift drops a part that is absent, not one that is empty"
    );
    assert_eq!(
        standard_card(&empty).lines().count(),
        3,
        "a place that comes to nothing is no line"
    );
}

#[test]
fn the_interval_is_cut_to_whole_seconds_and_a_problem_is_counted_in_the_singular() {
    assert_eq!(
        transcript_interval_title(Some(5.9)),
        "At most every 5 seconds"
    );
    assert_eq!(
        transcript_reading_summary(Some(5.0), true, 1),
        "Reading · 1 session with a problem"
    );
    assert_eq!(transcript_reading_summary(Some(5.0), true, 0), "Reading");
    assert_eq!(
        transcript_reading_summary(None, true, 3),
        "Not reading — a finished call stays until the turn ends",
        "off is off, whatever else is happening"
    );
}

#[test]
fn each_agent_is_named_as_its_picture_names_it() {
    assert_eq!(AgentSource::Claude.shown_name(), "Claude Code");
    assert_eq!(AgentSource::Codex.shown_name(), "Codex");
    assert!(standard_card(&codex_snapshot()).contains("Codex · Desktop · working"));
}

#[test]
fn the_widget_state_is_one_value() {
    let empty = WidgetState::default();
    let complaining = WidgetState {
        complaint: Some("Nothing can report to Agent Watch".to_owned()),
        ..WidgetState::default()
    };

    assert!(empty.sessions.is_empty() && empty.usage_limits.is_empty());
    assert_eq!(empty.complaint, None, "no complaint is the ordinary case");
    assert_ne!(
        empty, complaining,
        "a complaint alone is a change worth a redraw"
    );
}
