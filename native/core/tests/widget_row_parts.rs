//! What a row of the widget puts on screen, asked as answers rather than of views.
//!
//! The cases named as in Swift are `RowTemplateDrawingTests` and one case of
//! `RowResourcesTests`. Swift asks the row it drew — `drawnParts`, the labels in order, the
//! label read aloud, the width the dismiss column takes — and the case here asks for the
//! decision the row was drawn from. Two Swift cases are about points alone — the part that
//! gives way keeps its own colour, and a row that gives way after the gap fits its widget — and
//! stay with the shell. The cases after them exist only here.

mod support;

use agent_watch_core::presence;
use agent_watch_core::widget_row::{
    ResourceStyle, RowLayout, RowLayoutChange, RowModel, RowPart, RowPart::*,
};
use agent_watch_core::widget_row_parts::{
    DismissColumn, NO_FIGURE, TimerTone, WIDEST_MEMORY, accessible_row_name, dismiss_column,
    drawn_parts, flexible_index, resource_texts, row_counters, timer_tone, widest_load,
};
use agent_watch_core::widget_text::{compact_elapsed_between, row_part_text};
use agent_watch_core::{
    ActivityKind, AgentSource, Moment, MonitoringFault, ResourceFigure, RowDismissal,
    SessionActivity, SessionContextTelemetry, SessionMode, SessionPhase, SessionSnapshot,
};
use support::{moment, seconds, session};

const MEGABYTE: u64 = 1 << 20;

fn now() -> Moment {
    moment(1_000_000)
}

/// `testSession(title: "Fix the row", lastObservedAt: now)`.
fn fix_the_row() -> SessionSnapshot {
    let mut session = session(
        AgentSource::Claude,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now(),
    );
    session.title = Some("Fix the row".to_owned());
    session
}

fn giving_way(parts: &[RowPart], flexible: RowPart) -> RowLayout {
    RowLayout::new(parts).changing(RowLayoutChange {
        flexible: Some(flexible),
        ..RowLayoutChange::default()
    })
}

fn without_the_name() -> RowLayout {
    let parts: Vec<RowPart> = RowLayout::standard()
        .parts()
        .iter()
        .copied()
        .filter(|part| *part != Name)
        .collect();
    RowLayout::new(&parts)
}

fn keeping_the_column(keeps: bool) -> RowLayout {
    RowLayout::standard().changing(RowLayoutChange {
        reserves_dismiss_column: Some(keeps),
        ..RowLayoutChange::default()
    })
}

/// What the row's text parts read, in the order they are drawn, with the part that gives way
/// drawn from the row's model, as `setFlexibleText` puts it back.
fn drawn_texts(session: &SessionSnapshot, layout: &RowLayout) -> Vec<String> {
    let model = RowModel::new(session.clone(), now(), layout.clone(), false);
    drawn_parts(session, layout, false)
        .into_iter()
        .filter_map(|part| match part {
            Timer => Some(compact_elapsed_between(now(), session.last_observed_at)),
            _ if Some(part) == layout.flexible() => model.flexible_text().map(str::to_owned),
            _ => row_part_text(part, session, layout),
        })
        .collect()
}

// MARK: - RowTemplateDrawingTests

#[test]
fn the_row_draws_the_parts_in_the_order_the_template_gives() {
    let mut session = fix_the_row();
    session.context_telemetry = Some(SessionContextTelemetry {
        total_input_tokens: 85_000,
        used_percentage: None,
    });

    let layout = RowLayout::new(&[Context, Lamp, Gap, Timer]);

    assert_eq!(
        drawn_parts(&session, &layout, false),
        [Context, Lamp, Gap, Timer]
    );
}

#[test]
fn a_part_the_session_cannot_fill_is_left_out() {
    let healthy = fix_the_row();

    let layout = RowLayout::new(&[Timer, Fault, Lamp, Gap]);

    assert_eq!(drawn_parts(&healthy, &layout, false), [Timer, Lamp, Gap]);
}

#[test]
fn the_part_that_gives_way_goes_back_where_the_template_puts_it() {
    let mut session = fix_the_row();
    session.git_branch = Some("feature/probe".to_owned());
    let layout = giving_way(&[Timer, Name, Branch, Gap], Branch);

    let drawn = drawn_parts(&session, &layout, false);

    assert_eq!(flexible_index(&drawn, layout.flexible()), Some(2));
    assert_eq!(
        drawn_texts(&session, &layout),
        ["0s", "Fix the row", "feature/probe"]
    );
}

#[test]
fn counters_standing_before_the_part_that_gives_way_do_not_shift_it() {
    let mut session = fix_the_row();
    session.activities = vec![
        SessionActivity::new("a", ActivityKind::Shell, now()),
        SessionActivity::new("b", ActivityKind::Tool, now()),
    ];
    session.git_branch = Some("feature/probe".to_owned());
    let layout = giving_way(&[Timer, Counters, Branch, Gap], Branch);

    let drawn = drawn_parts(&session, &layout, false);

    assert_eq!(drawn, [Timer, Counters, Branch, Gap]);
    assert_eq!(
        flexible_index(&drawn, layout.flexible()),
        Some(2),
        "the branch went in after the counter block, not into the middle of it"
    );
}

#[test]
fn the_row_is_named_after_the_session_and_not_after_the_part_that_gives_way() {
    let mut session = fix_the_row();
    session.git_branch = Some("feature/probe".to_owned());
    let layout = giving_way(&[Timer, Name, Branch, Gap], Branch);

    assert_eq!(accessible_row_name(&session, &layout), "Fix the row");
}

#[test]
fn a_name_with_no_room_to_be_drawn_is_still_the_rows_name() {
    assert_eq!(
        accessible_row_name(&fix_the_row(), &RowLayout::standard()),
        "Fix the row"
    );
}

#[test]
fn the_mark_after_a_missing_name_is_not_read_aloud() {
    let mut session = fix_the_row();
    session.title = None;
    session.project_name = Some("agent-watch".to_owned());

    assert_eq!(
        accessible_row_name(&session, &RowLayout::standard()),
        "[still no name] in agent-watch"
    );
}

#[test]
fn a_template_without_the_name_leaves_the_row_with_the_bare_fact_of_a_session() {
    assert_eq!(
        accessible_row_name(&fix_the_row(), &without_the_name()),
        "Session"
    );
}

#[test]
fn keeping_the_column_lines_up_a_working_row_with_a_finished_one() {
    let working = RowDismissal::NotOffered {
        until: now().after(seconds(1_800)),
    };

    assert_eq!(
        dismiss_column(working, &keeping_the_column(true)),
        DismissColumn::HeldOpen
    );
    assert_eq!(
        dismiss_column(RowDismissal::Now, &keeping_the_column(true)),
        DismissColumn::Button { enabled: true }
    );
}

#[test]
fn giving_the_column_up_leaves_the_working_row_wider_inside() {
    let working = RowDismissal::NotOffered {
        until: now().after(seconds(1_800)),
    };

    assert_eq!(
        dismiss_column(working, &RowLayout::standard()),
        DismissColumn::None
    );
    assert_eq!(
        dismiss_column(RowDismissal::Now, &RowLayout::standard()),
        DismissColumn::Button { enabled: true }
    );
}

// MARK: - RowResourcesTests

#[test]
fn the_load_column_keeps_room_for_three_digits_and_a_larger_load_is_not_cut() {
    assert_eq!(widest_load(14), "999%");
    assert_eq!(widest_load(10), "999%");
    assert_eq!(widest_load(8), "800%");

    assert_eq!(
        resource_texts(
            ResourceStyle::Processor,
            Some(ResourceFigure {
                footprint: 9 * MEGABYTE,
                cpu_load: Some(13.0)
            })
        ),
        ["1300%"]
    );
}

// MARK: - Only here

#[test]
fn every_part_with_something_to_say_is_drawn_and_none_without() {
    let every: Vec<RowPart> = RowPart::ALL.to_vec();
    let layout = RowLayout::new(&every);
    let mut full = fix_the_row();
    full.project_name = Some("agent-watch".to_owned());
    full.git_branch = Some("main".to_owned());
    full.model_name = Some("claude-opus-5".to_owned());
    full.client_kind = Some(agent_watch_core::SessionClientKind::Cli);
    full.thread_kind = Some(agent_watch_core::SessionThreadKind::Review);
    full.monitoring_fault = Some(MonitoringFault::TranscriptNotFound);
    full.activities = vec![SessionActivity::new("a", ActivityKind::Shell, now())];
    full.context_telemetry = Some(SessionContextTelemetry {
        total_input_tokens: 1,
        used_percentage: None,
    });

    assert_eq!(drawn_parts(&full, &layout, true), every);

    let mut bare = fix_the_row();
    bare.title = None;
    let flexible = layout.flexible();
    assert_eq!(flexible, Some(Name), "the first part that can give way");
    assert_eq!(
        drawn_parts(&bare, &layout, false),
        [Timer, Lamp, Agent, Name, Gap],
        "the part that gives way keeps its place even with nothing to draw in it"
    );
}

#[test]
fn a_template_without_a_part_that_gives_way_has_no_place_for_one() {
    let layout = RowLayout::new(&[Timer, Lamp, Gap]);
    let drawn = drawn_parts(&fix_the_row(), &layout, false);

    assert_eq!(layout.flexible(), None);
    assert_eq!(flexible_index(&drawn, layout.flexible()), None);
    assert_eq!(
        flexible_index(&[Timer, Gap], Some(Name)),
        None,
        "a part not drawn has no place among the drawn"
    );
}

#[test]
fn the_counter_block_draws_only_the_kinds_the_template_asks_for() {
    let mut session = fix_the_row();
    session.activities = vec![
        SessionActivity::new("a", ActivityKind::Shell, now()),
        SessionActivity::new("b", ActivityKind::Tool, now()),
    ];
    let tools_only = RowLayout::new(&[Counters, Gap]).changing(RowLayoutChange {
        counter_kinds: Some([ActivityKind::Tool].into_iter().collect()),
        ..RowLayoutChange::default()
    });
    let subagents_only = RowLayout::new(&[Counters, Gap]).changing(RowLayoutChange {
        counter_kinds: Some([ActivityKind::Subagent].into_iter().collect()),
        ..RowLayoutChange::default()
    });

    assert_eq!(
        row_counters(&session, &tools_only),
        [(ActivityKind::Tool, 1)]
    );
    assert_eq!(
        row_counters(&session, &RowLayout::new(&[Counters, Gap])),
        [(ActivityKind::Shell, 1), (ActivityKind::Tool, 1)]
    );
    assert_eq!(
        drawn_parts(&session, &subagents_only, false),
        [Gap],
        "a block with nothing it counts is not drawn"
    );
}

#[test]
fn a_greyed_button_stands_until_the_row_may_go() {
    let waiting = RowDismissal::NotYet {
        at: now().after(seconds(60)),
    };

    assert_eq!(
        dismiss_column(waiting, &RowLayout::standard()),
        DismissColumn::Button { enabled: false }
    );
    assert_eq!(
        dismiss_column(waiting, &keeping_the_column(true)),
        DismissColumn::Button { enabled: false }
    );
}

#[test]
fn the_figures_read_a_dash_until_a_reading_gives_them() {
    let first = ResourceFigure {
        footprint: 612 * MEGABYTE,
        cpu_load: None,
    };
    let second = ResourceFigure {
        footprint: 1536 * MEGABYTE,
        cpu_load: Some(0.4),
    };

    assert_eq!(
        resource_texts(ResourceStyle::Both, None),
        [NO_FIGURE, NO_FIGURE]
    );
    assert_eq!(
        resource_texts(ResourceStyle::Both, Some(first)),
        ["612 MB", NO_FIGURE],
        "the first reading has no load to count from"
    );
    assert_eq!(
        resource_texts(ResourceStyle::Both, Some(second)),
        ["1.5 GB", "40%"]
    );
    assert_eq!(
        resource_texts(ResourceStyle::Memory, Some(second)),
        ["1.5 GB"]
    );
    assert_eq!(resource_texts(ResourceStyle::Processor, None), [NO_FIGURE]);
    assert_eq!(NO_FIGURE, "–");
    assert_eq!(WIDEST_MEMORY, ["1023 MB", "99.9 GB"]);
}

#[test]
fn the_timer_takes_its_tone_from_freshness_and_no_signal_from_its_lamp() {
    let mut working = fix_the_row();
    working.phase = SessionPhase::Executing;

    assert_eq!(
        timer_tone(&working, now().after(seconds(14))),
        TimerTone::Current
    );
    assert_eq!(
        timer_tone(&working, now().after(seconds(15))),
        TimerTone::Quiet
    );
    assert_eq!(
        timer_tone(&working, now().after(seconds(60))),
        TimerTone::Stale
    );

    let resting = fix_the_row();
    assert_eq!(
        timer_tone(&resting, now().after(seconds(600))),
        TimerTone::Current,
        "a resting session is silent for a reason the lamp already gives"
    );

    let mut lost = working.clone();
    lost.phase = SessionPhase::Disconnected;
    assert_eq!(timer_tone(&lost, now()), TimerTone::NoSignal);
    assert_eq!(
        timer_tone(&lost, now().after(seconds(10_000))),
        TimerTone::NoSignal,
        "freshness stopped tracking it; the lamp's colour did not"
    );
}

#[test]
fn the_dismissal_the_column_reads_is_the_rows_own() {
    let mut finished = fix_the_row();
    finished.phase = SessionPhase::Completed;

    assert_eq!(
        dismiss_column(
            presence::dismissal(&finished, now()),
            &RowLayout::standard()
        ),
        DismissColumn::Button { enabled: false }
    );
    assert_eq!(
        dismiss_column(
            presence::dismissal(&finished, now().after(seconds(1_800))),
            &RowLayout::standard()
        ),
        DismissColumn::Button { enabled: true }
    );
}
