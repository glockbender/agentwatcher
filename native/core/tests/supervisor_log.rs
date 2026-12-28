//! What the event log says about sessions. The cases named after `SessionSupervisorTests` check
//! the words those cases look for; the rest pin every line in full.

use crate::support::moment;
use agent_watch_core::engine::{
    AgentEnd, Departure, DepartureReason, EventIngestionError, IngestNote, RowChange, Withholding,
};
use agent_watch_core::supervisor_log;
use agent_watch_core::supervisor_log::{
    UNREADABLE, continued_note, dialog_gone_note, fact_name, fault_note, ingestion_refusal, label,
    label_of_id, refusal, refused_fact_note, refused_note, release_note, terminal_closed_note,
    transcript_fact_note, unnamed_copy_note, viewer_found_note, viewer_gone_note, withheld_note,
};
use agent_watch_core::{
    ActivityKind, AgentSource, EventKind, EventNormalizationError, HookCaptureError,
    HookIngressError, MonitoringFault, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot, TranscriptFact,
};

fn session(source: AgentSource) -> SessionSnapshot {
    crate::support::session(
        source,
        SessionMode::Unknown,
        SessionPhase::Idle,
        moment(100),
    )
}

// MARK: - SessionSupervisorTests

#[test]
fn a_background_session_without_a_turn_gets_no_row_and_is_said_out_loud() {
    let start = crate::support::event(
        AgentSource::Claude,
        "spare",
        EventKind::SessionStarted,
        moment(100),
    );

    let note = withheld_note(&start, Some(Withholding::AnnouncedItself));

    assert!(note.contains("no row until it takes a turn"), "{note}");
}

#[test]
fn a_transcript_fact_for_a_session_this_app_does_not_have_is_said_out_loud() {
    let line = refused_fact_note(
        "id_nobody",
        &TranscriptFact::CallReturned {
            activity_id: "id_call".to_owned(),
            at: moment(105),
        },
    );

    assert!(line.contains("id_nobody"), "{line}");
    assert!(line.contains("· transcript ·"), "{line}");
    assert!(line.contains("refused"), "{line}");
}

// Only on this side

#[test]
fn every_line_about_a_session_starts_with_its_agent_and_identifier() {
    assert_eq!(
        label(&session(AgentSource::Claude)),
        "Claude · claude:session-0"
    );
    assert_eq!(
        label(&session(AgentSource::Codex)),
        "Codex · codex:session-0"
    );
    assert_eq!(label_of_id("codex:gone"), "Codex · codex:gone");
    assert_eq!(
        label_of_id("claude:a:b"),
        "Claude · claude:a:b",
        "the agent is what stands before the first colon"
    );
    assert_eq!(
        label_of_id("unknown"),
        "unknown · unknown",
        "an identifier of no agent keeps its own spelling"
    );
}

#[test]
fn each_withheld_row_is_said_in_its_own_words() {
    let end = crate::support::event(
        AgentSource::Codex,
        "spare",
        EventKind::SessionEnded,
        moment(100),
    );
    let said = |withheld| withheld_note(&end, withheld);

    assert_eq!(
        said(Some(Withholding::EndedWithoutWorking)),
        "Codex · codex:spare · background session ended without taking a turn; it never had a row"
    );
    assert_eq!(
        said(Some(Withholding::EndedAfterItsRowWasDismissed)),
        "Codex · codex:spare · a removed session reported its end; no row for it"
    );
    let announced =
        "Codex · codex:spare · background session started; no row until it takes a turn";
    assert_eq!(said(Some(Withholding::AnnouncedItself)), announced);
    assert_eq!(said(None), announced);
}

#[test]
fn a_copy_joining_or_leaving_a_row_is_said() {
    let row = session(AgentSource::Claude);

    assert_eq!(
        continued_note(&row, true, true),
        "Claude · claude:session-0 · continued in the background by a copy of the session; the copy's own row folded in"
    );
    assert_eq!(
        continued_note(&row, false, false),
        "Claude · claude:session-0 · continued in another process by a copy of the session"
    );
    assert_eq!(
        release_note(&row, 1, false),
        "Claude · claude:session-0 · works on beside its copy; the copy is a row of its own from here on"
    );
    assert_eq!(
        release_note(&row, 2, false),
        "Claude · claude:session-0 · works on beside its copies; they are rows of their own from here on"
    );
    assert_eq!(
        release_note(&row, 1, true),
        "Claude · claude:session-0 · reopened: the copy that closed this row had ended, and the session itself works on"
    );
    assert_eq!(
        unnamed_copy_note(&row),
        "Claude · claude:session-0 · started as a copy of a session this app cannot name; a row of its own"
    );
}

#[test]
fn each_refusal_says_what_was_refused_and_nothing_off_the_channel() {
    assert_eq!(
        refusal(&HookIngressError::Capture(
            HookCaptureError::UnsupportedDeclaredEvent
        )),
        "a hook name this app does not handle"
    );
    assert_eq!(
        refusal(&HookIngressError::Capture(
            HookCaptureError::ExpectedJsonObject
        )),
        "an event whose payload is not an object"
    );
    assert_eq!(
        refusal(&HookIngressError::UnsupportedSchemaVersion(7)),
        "an event in protocol version 7, which this app does not speak"
    );
    assert_eq!(
        ingestion_refusal(&EventIngestionError::UnsupportedSchemaVersion(-2)),
        "an event in protocol version -2, which this app does not speak"
    );
    let unnamed = EventNormalizationError::MissingSessionId;
    assert_eq!(
        refusal(&HookIngressError::Normalization(unnamed.clone())),
        unnamed.safe_description()
    );
    assert_eq!(UNREADABLE, "an event this app could not read");
    assert_eq!(
        refused_note(AgentSource::Codex, UNREADABLE),
        "Codex · refused an event this app could not read"
    );
}

#[test]
fn each_transcript_fact_has_a_name() {
    let at = moment(5);
    let id = || "id_call".to_owned();
    let named = [
        (
            TranscriptFact::CodexQuestionAsked {
                activity_id: id(),
                at,
            },
            "Codex question opened",
        ),
        (
            TranscriptFact::CodexQuestionAnswered {
                activity_id: id(),
                at,
            },
            "Codex question answered",
        ),
        (
            TranscriptFact::TurnRateLimited { at },
            "usage limit reached",
        ),
        (TranscriptFact::TurnFailed { at }, "turn failed"),
        (
            TranscriptFact::CodexTextSubmitted { at },
            "text submitted in Codex",
        ),
        (
            TranscriptFact::CallStarted {
                activity_id: id(),
                kind: ActivityKind::BackgroundTask,
                at,
            },
            "backgroundTask call started",
        ),
        (
            TranscriptFact::CallReturned {
                activity_id: id(),
                at,
            },
            "call ended",
        ),
        (
            TranscriptFact::CallFailed {
                activity_id: id(),
                at,
            },
            "call failed",
        ),
        (
            TranscriptFact::WorkEnded {
                activity_id: id(),
                at,
            },
            "background work ended",
        ),
        (TranscriptFact::TurnInterrupted { at }, "turn interrupted"),
    ];
    for (fact, name) in &named {
        assert_eq!(fact_name(fact), *name);
    }

    let fact = &named[1].0;
    assert_eq!(
        transcript_fact_note(&session(AgentSource::Codex), fact),
        "Codex · codex:session-0 · transcript · Codex question answered"
    );
    assert_eq!(
        refused_fact_note("id_nobody", fact),
        "id_nobody · transcript · refused Codex question answered — no such session"
    );
}

#[test]
fn a_fault_is_said_with_its_detail_and_its_recovery_without() {
    let row = session(AgentSource::Claude);

    assert_eq!(
        fault_note(
            &row,
            Some(MonitoringFault::TranscriptUnreadable),
            Some("read failed at seek")
        ),
        "Claude · claude:session-0 · transcript unreadable · read failed at seek"
    );
    assert_eq!(
        fault_note(&row, Some(MonitoringFault::UnexplainedSilence), None),
        "Claude · claude:session-0 · unexplained silence"
    );
    assert_eq!(
        fault_note(&row, None, Some("ignored")),
        "Claude · claude:session-0 · monitoring recovered"
    );
}

#[test]
fn a_terminal_gone_or_found_is_said() {
    let row = session(AgentSource::Claude);

    assert_eq!(
        dialog_gone_note(&row),
        "Claude · claude:session-0 · record · the dialog is gone"
    );
    assert_eq!(
        terminal_closed_note(&row),
        "Claude · claude:session-0 · terminal closed; its agent hangs without it"
    );
    assert_eq!(
        viewer_gone_note(&row),
        "Claude · claude:session-0 · its terminal is gone; a click now opens it with `claude attach`"
    );
    assert_eq!(
        viewer_found_note(&row),
        "Claude · claude:session-0 · on screen in the terminal that sent it to the background; a click goes there"
    );
}

#[test]
fn what_an_event_did_to_the_rows_is_said_in_order() {
    let row = session(AgentSource::Claude);
    let landed = |note| RowChange {
        row: Some(row.clone()),
        withheld: None,
        rows_that_left: Vec::new(),
        note,
    };
    let mut start = crate::support::event(
        AgentSource::Claude,
        "session-0",
        EventKind::SessionStarted,
        moment(100),
    );
    assert_eq!(
        supervisor_log::arrival_notes(&start, &landed(None)),
        Vec::<String>::new(),
        "an ordinary event says nothing of its own"
    );

    let mut closed = session(AgentSource::Claude);
    closed.phase = SessionPhase::SessionClosed;
    let left = |reason| Departure {
        row: closed.clone(),
        reason,
    };
    let withheld = RowChange {
        row: None,
        withheld: Some(Withholding::AnnouncedItself),
        rows_that_left: vec![
            left(DepartureReason::ClaimedByItsOwnSession),
            left(DepartureReason::ItsProcessNowRunsAnother),
        ],
        note: None,
    };
    assert_eq!(
        supervisor_log::arrival_notes(&start, &withheld),
        [
            "Claude · claude:session-0 · closed session dropped; its process now runs another"
                .to_owned(),
            withheld_note(&start, Some(Withholding::AnnouncedItself)),
        ],
        "a row claimed by its own session is no news"
    );

    let joined = landed(Some(IngestNote::Continued {
        folded_own_row: true,
    }));
    assert_eq!(
        supervisor_log::arrival_notes(&start, &joined),
        [continued_note(&row, false, true)]
    );
    start.client_kind = Some(SessionClientKind::Background);
    assert_eq!(
        supervisor_log::arrival_notes(&start, &joined),
        [continued_note(&row, true, true)]
    );
    let released = landed(Some(IngestNote::Released {
        copies: vec!["claude:a".to_owned(), "claude:b".to_owned()],
        row_was_closed: false,
    }));
    assert_eq!(
        supervisor_log::arrival_notes(&start, &released),
        [release_note(&row, 2, false)]
    );

    start.started_as_copy = true;
    assert_eq!(
        supervisor_log::arrival_notes(&start, &landed(None)),
        [unnamed_copy_note(&row)]
    );
    start.forked_from_session_id = Some("original".to_owned());
    assert_eq!(
        supervisor_log::arrival_notes(&start, &landed(None)),
        Vec::<String>::new(),
        "a copy that names its original is no surprise"
    );
}

#[test]
fn silence_a_removed_row_and_a_reset_beacon_are_said() {
    let row = session(AgentSource::Codex);

    assert_eq!(
        supervisor_log::no_signal_note(&row),
        "Codex · codex:session-0 · no signal"
    );
    assert_eq!(
        supervisor_log::removed_note(&row),
        "Codex · codex:session-0 · session removed"
    );
    assert_eq!(
        supervisor_log::ended_as_asked_note(&row),
        "Codex · codex:session-0 · its agent ended as asked; session removed"
    );
    assert_eq!(
        supervisor_log::beacon_reset_note(&row),
        "Codex · codex:session-0 · Codex question beacon reset"
    );
}

#[test]
fn an_agent_found_running_and_its_end_are_said() {
    let row = session(AgentSource::Claude);

    assert_eq!(
        supervisor_log::unheard_agent_note(&row),
        "Claude · claude:session-0 · agent running, nothing heard from it"
    );
    assert_eq!(
        supervisor_log::withdrawn_note(row.id()),
        "Claude · claude:session-0 · agent gone; row withdrawn"
    );
    assert_eq!(
        supervisor_log::agent_end_note(&AgentEnd::Closed(row.clone())),
        "Claude · claude:session-0 · session closed"
    );
    assert_eq!(
        supervisor_log::agent_end_note(&AgentEnd::Withdrawn(row)),
        "Claude · claude:session-0 · agent process ended"
    );
}
