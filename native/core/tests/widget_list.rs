//! What the widget's list decides without points: when the hover card appears, stays and
//! closes, the order of the rows, which usage lines are shown and what the counters of hidden
//! rows say.
//!
//! The cases named as in Swift are `HoverCardStateTests` and the row-order cases of
//! `WidgetLayoutTests`. Which rows count as hidden is a rule over rectangles
//! (`HiddenRowCountTests`) and stays with the shell, like where the card lands
//! (`SessionHoverCardTests`). The cases after them exist only here: Swift checks the usage lines
//! and the counters' words only on a list it really lays out.

mod support;

use agent_watch_core::widget_card::{
    HoverCardAction, HoverCardState, MAX_USAGE_LINES, OverflowBadge, attention_summary_phrase,
    ordered_for_display, overflow_badge, shown_usage_limits,
};
use agent_watch_core::{
    AgentSource, AgentUsageLimits, SessionAttention, SessionMode, SessionPhase, SessionSnapshot,
};
use support::{moment, session_at_index};

fn arm(id: &str) -> HoverCardAction {
    HoverCardAction::Arm {
        session_id: id.to_owned(),
    }
}

fn present(id: &str) -> HoverCardAction {
    HoverCardAction::Present {
        session_id: id.to_owned(),
    }
}

fn reattach(id: &str) -> HoverCardAction {
    HoverCardAction::Reattach {
        session_id: id.to_owned(),
    }
}

// MARK: - When the card appears, stays and closes

/// The bug this type exists to keep fixed. The list is rebuilt on every event, which hands the
/// pointer a new view for the same session; that view reports an arrival although the pointer
/// never moved. Re-arming on it restarted the countdown every couple of seconds.
#[test]
fn a_rebuilt_row_under_a_resting_pointer_does_not_restart_the_countdown() {
    let mut hover = HoverCardState::new();
    assert_eq!(hover.pointer_entered("a"), arm("a"));

    assert_eq!(hover.pointer_entered("a"), HoverCardAction::None);
}

#[test]
fn moving_to_another_row_starts_that_rows_countdown() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");

    assert_eq!(hover.pointer_entered("b"), arm("b"));
}

/// A row being replaced reports its own exit on the way out. Acting on that would close the
/// card under a pointer that had already moved to the next row.
#[test]
fn a_row_left_behind_cannot_close_somebody_elses_card() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");
    hover.pointer_entered("b");

    assert_eq!(hover.pointer_left("a"), HoverCardAction::None);
    assert_eq!(hover.hovered_session_id(), Some("b"));
}

#[test]
fn leaving_the_row_the_pointer_is_on_closes_the_card() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");

    assert_eq!(hover.pointer_left("a"), HoverCardAction::Dismiss);
    assert_eq!(hover.hovered_session_id(), None);
}

#[test]
fn leaving_the_widget_closes_the_card() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");

    assert_eq!(hover.pointer_left_widget(), HoverCardAction::Dismiss);
}

/// The widget reports the pointer leaving whether or not it was on a row, and closing a card
/// nobody opened is a window call for nothing.
#[test]
fn leaving_a_widget_no_row_was_hovered_on_asks_for_nothing() {
    let mut hover = HoverCardState::new();

    assert_eq!(hover.pointer_left_widget(), HoverCardAction::None);
}

/// Half a second is long enough for the pointer to be somewhere else entirely.
#[test]
fn the_countdown_only_shows_the_session_the_pointer_is_still_on() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");
    hover.pointer_entered("b");

    assert_eq!(hover.countdown_finished("a"), HoverCardAction::None);
    assert_eq!(hover.countdown_finished("b"), present("b"));
}

/// A rebuild leaves the card where it is. What it needs is the row's highlight put back — the
/// replacement row gets no arrival of its own if the pointer has not moved.
#[test]
fn a_rebuild_leaves_an_open_card_alone_and_reattaches_its_row() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");

    assert_eq!(hover.sessions_changed(["a", "b"]), reattach("a"));
    assert_eq!(hover.hovered_session_id(), Some("a"));
}

/// The other bug: a card describing a session that is no longer in the list.
#[test]
fn a_card_closes_when_its_session_leaves_the_list() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");

    assert_eq!(hover.sessions_changed(["b"]), HoverCardAction::Dismiss);
    assert_eq!(hover.hovered_session_id(), None);
}

/// The commonest situation of all: sessions change twice a second and the pointer is nowhere
/// near the widget.
#[test]
fn a_list_change_with_the_pointer_elsewhere_asks_for_nothing() {
    let mut hover = HoverCardState::new();

    assert_eq!(hover.sessions_changed(["a"]), HoverCardAction::None);
}

/// The countdown outlives the pointer by up to half a second, and a timer cannot be un-fired:
/// a card must never appear over a widget the pointer has already left.
#[test]
fn a_countdown_that_outlives_the_pointer_shows_nothing() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");
    hover.pointer_left_widget();

    assert_eq!(hover.countdown_finished("a"), HoverCardAction::None);
}

/// After the card closes, coming back to the same row is a new arrival: the countdown starts
/// again rather than being taken for a rebuild.
#[test]
fn coming_back_to_a_row_after_the_card_closed_starts_the_countdown_again() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");
    hover.pointer_left("a");

    assert_eq!(hover.pointer_entered("a"), arm("a"));
}

/// A session that left the list is forgotten, so a countdown still running for it shows
/// nothing and a later row with the pointer on it arms afresh.
#[test]
fn a_session_that_left_the_list_is_forgotten() {
    let mut hover = HoverCardState::new();
    hover.pointer_entered("a");
    hover.sessions_changed(["b"]);

    assert_eq!(hover.countdown_finished("a"), HoverCardAction::None);
    assert_eq!(hover.sessions_changed(["a"]), HoverCardAction::None);
    assert_eq!(hover.pointer_entered("a"), arm("a"));
}

// MARK: - Row order

fn row(index: i64) -> SessionSnapshot {
    session_at_index(
        index,
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        moment(1_000),
    )
}

fn arrival_order(sessions: &[SessionSnapshot]) -> Vec<i64> {
    ordered_for_display(sessions)
        .into_iter()
        .map(|session| session.arrival_index)
        .collect()
}

#[test]
fn live_sessions_keep_the_order_they_arrived_in() {
    assert_eq!(arrival_order(&[row(2), row(0), row(1)]), [0, 1, 2]);
}

/// The complaint this answers: sorting by the most recent event kept lifting whichever session
/// had just spoken to the top, so rows moved under the pointer.
#[test]
fn the_most_recent_event_does_not_change_the_order() {
    let mut older = row(0);
    older.last_observed_at = moment(0);
    let mut newer = row(1);
    newer.last_observed_at = moment(10_000);

    assert_eq!(arrival_order(&[older.clone(), newer.clone()]), [0, 1]);
    assert_eq!(arrival_order(&[newer, older]), [0, 1]);
}

#[test]
fn closed_sessions_sink_below_the_live_ones_and_keep_their_own_order() {
    let mut first_closed = row(0);
    first_closed.phase = SessionPhase::SessionClosed;
    let mut second_closed = row(1);
    second_closed.phase = SessionPhase::SessionClosed;

    assert_eq!(
        arrival_order(&[first_closed, second_closed, row(2)]),
        [2, 0, 1]
    );
}

/// `no signal` is reversible: one event brings the session back. Sinking it would move the row
/// twice for a state that may not last a minute.
#[test]
fn a_disconnected_session_stays_where_it_is() {
    let mut disconnected = row(0);
    disconnected.phase = SessionPhase::Disconnected;

    assert_eq!(arrival_order(&[row(1), disconnected]), [0, 1]);
}

// MARK: - Usage lines

fn limits(source: AgentSource, observed: i64) -> AgentUsageLimits {
    AgentUsageLimits {
        source,
        five_hour: None,
        seven_day: None,
        observed_at: moment(observed),
    }
}

#[test]
fn usage_lines_stand_in_the_order_of_the_agents_names() {
    let given = [
        limits(AgentSource::Codex, 1),
        limits(AgentSource::Claude, 2),
    ];

    let shown: Vec<AgentSource> = shown_usage_limits(&given)
        .into_iter()
        .map(|limits| limits.source)
        .collect();

    assert_eq!(shown, [AgentSource::Claude, AgentSource::Codex]);
}

/// One line per agent is the most there is room for; a third is never drawn, whichever came
/// first.
#[test]
fn no_more_than_two_usage_lines_are_shown() {
    let given = [
        limits(AgentSource::Codex, 1),
        limits(AgentSource::Codex, 2),
        limits(AgentSource::Claude, 3),
    ];

    let shown: Vec<(AgentSource, i64)> = shown_usage_limits(&given)
        .into_iter()
        .map(|limits| {
            (
                limits.source,
                limits.observed_at.unix_nanoseconds() / 1_000_000_000,
            )
        })
        .collect();

    assert_eq!(MAX_USAGE_LINES, 2);
    assert_eq!(shown, [(AgentSource::Claude, 3), (AgentSource::Codex, 1)]);
}

#[test]
fn without_limits_there_is_no_usage_line() {
    assert!(shown_usage_limits(&[]).is_empty());
}

// MARK: - Counters of hidden rows

#[test]
fn the_summary_phrase_says_each_state_in_the_menus_words() {
    assert_eq!(
        SessionAttention::ALL
            .into_iter()
            .map(|attention| attention_summary_phrase(attention, 3))
            .collect::<Vec<_>>(),
        ["3 need you", "3 working", "3 done", "3 idle", "3 closed"]
    );
    assert_eq!(
        attention_summary_phrase(SessionAttention::NeedsPerson, 1),
        "1 needs you"
    );
    assert_eq!(
        attention_summary_phrase(SessionAttention::Working, 1),
        "1 working"
    );
}

#[test]
fn a_counter_stands_only_while_rows_are_hidden() {
    assert_eq!(overflow_badge(0, 0), None);
    assert_eq!(
        overflow_badge(5, 0),
        Some(OverflowBadge {
            count: "+5".to_owned(),
            needing_you: None,
        })
    );
}

/// `+5 · 2 need you`: the rows that need a person are named in the words of the menu's summary,
/// separator and all in their own run so the shell can colour it.
#[test]
fn a_counter_names_the_hidden_rows_that_need_a_person() {
    assert_eq!(
        overflow_badge(5, 2),
        Some(OverflowBadge {
            count: "+5".to_owned(),
            needing_you: Some(" · 2 need you".to_owned()),
        })
    );
    assert_eq!(
        overflow_badge(1, 1).and_then(|badge| badge.needing_you),
        Some(" · 1 needs you".to_owned())
    );
}
