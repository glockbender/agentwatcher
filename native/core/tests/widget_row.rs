//! The widget's row: its template, how the settings file keeps it and what a new set of rows
//! changes in the list.
//!
//! The cases named as in Swift are `RowLayoutTests`, `RowLayoutStoreTests` and
//! `RowListUpdateTests`. The ones after them exist only here; the mutation check of
//! `docs/rust-core-widget.md` says which of them stand where no Swift case does.

use std::collections::{BTreeMap, BTreeSet};

use agent_watch_core::json::JsonValue;
use agent_watch_core::session::ActivityKind;
use agent_watch_core::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    row_layout_from_settings, row_layout_key, row_layout_settings, row_list_update,
};

use RowPart::{Agent, Branch, Context, Counters, Fault, Gap, Lamp, Name, Resources, Timer};

fn kinds(list: &[ActivityKind]) -> BTreeSet<ActivityKind> {
    list.iter().copied().collect()
}

fn all_kinds() -> BTreeSet<ActivityKind> {
    ActivityKind::ALL.into_iter().collect()
}

fn with_flexible(parts: &[RowPart], flexible: RowPart) -> RowLayout {
    RowLayout::new(parts).changing(RowLayoutChange {
        flexible: Some(flexible),
        ..RowLayoutChange::default()
    })
}

fn settings(pairs: &[(&str, JsonValue)]) -> BTreeMap<String, JsonValue> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

fn text(value: &str) -> JsonValue {
    JsonValue::String(value.to_owned())
}

// MARK: - RowLayoutTests

#[test]
fn a_template_with_no_gap_gets_one_at_its_end() {
    assert_eq!(
        RowLayout::new(&[Timer, Lamp, Name]).parts(),
        [Timer, Lamp, Name, Gap]
    );
}

#[test]
fn a_second_gap_is_dropped() {
    assert_eq!(
        RowLayout::new(&[Timer, Gap, Name, Gap, Context]).parts(),
        [Timer, Gap, Name, Context]
    );
}

#[test]
fn a_part_named_twice_is_kept_only_where_it_first_stands() {
    assert_eq!(
        RowLayout::new(&[Timer, Name, Gap, Name, Context]).parts(),
        [Timer, Name, Gap, Context]
    );
}

#[test]
fn the_default_template_is_the_row_the_app_always_drew() {
    let layout = RowLayout::standard();

    assert_eq!(
        layout.parts(),
        [Timer, Lamp, Agent, Fault, Name, Gap, Counters, Context]
    );
    assert_eq!(layout.flexible(), Some(Name));
}

#[test]
fn a_template_with_no_parts_in_it_is_the_gap_alone() {
    assert_eq!(RowLayout::new(&[]).parts(), [Gap]);
}

#[test]
fn a_template_says_whether_it_draws_a_part() {
    let layout = RowLayout::new(&[Timer, Lamp, Gap, Context]);

    assert!(!layout.shows(Name));
    assert!(layout.shows(Context));
}

#[test]
fn the_kinds_of_counter_are_kept_as_chosen() {
    let chosen = kinds(&[ActivityKind::Shell, ActivityKind::Tool]);
    let layout = RowLayout::new(&[Counters, Gap]).changing(RowLayoutChange {
        counter_kinds: Some(chosen.clone()),
        ..RowLayoutChange::default()
    });

    assert_eq!(layout.counter_kinds(), &chosen);
}

#[test]
fn a_counter_block_with_no_kinds_chosen_counts_them_all() {
    let layout = RowLayout::new(&[Counters, Gap]).changing(RowLayoutChange {
        counter_kinds: Some(BTreeSet::new()),
        ..RowLayoutChange::default()
    });

    assert_eq!(layout.counter_kinds(), &all_kinds());
}

#[test]
fn the_part_chosen_to_give_way_is_kept() {
    assert_eq!(
        with_flexible(&[Timer, Name, Branch, Gap], Branch).flexible(),
        Some(Branch)
    );
}

#[test]
fn a_part_that_gives_way_but_is_not_in_the_template_is_replaced_by_the_first_that_can() {
    assert_eq!(
        with_flexible(&[Timer, Name, Gap], Branch).flexible(),
        Some(Name)
    );
}

#[test]
fn a_part_with_nothing_to_give_up_cannot_be_the_one_that_gives_way() {
    assert_eq!(
        with_flexible(&[Timer, Lamp, Name, Gap], Lamp).flexible(),
        Some(Name)
    );
}

#[test]
fn a_template_of_fixed_widths_has_no_part_that_gives_way() {
    assert_eq!(
        with_flexible(&[Timer, Lamp, Gap, Context], Name).flexible(),
        None
    );
}

// MARK: - RowLayoutStoreTests, the half about the values
//
// `testALaunchWithNoTemplateWritesTheAppsOwnOut` and
// `testATemplateInTheFileSurvivesTheNextLaunchsSeeding` are about how the settings file seeds
// its defaults, and wait for that file (step 3.3 of the Windows plan).

#[test]
fn a_file_that_says_nothing_gives_the_row_the_app_always_drew() {
    assert_eq!(
        row_layout_from_settings(&BTreeMap::new()),
        RowLayout::standard()
    );
}

#[test]
fn an_order_written_to_the_file_is_the_order_read() {
    let read = row_layout_from_settings(&settings(&[(
        row_layout_key::PARTS,
        text("lamp,name,gap,timer"),
    )]));

    assert_eq!(read.parts(), [Lamp, Name, Gap, Timer]);
}

#[test]
fn an_order_written_by_hand_with_spaces_is_read_the_same() {
    let read = row_layout_from_settings(&settings(&[
        (row_layout_key::PARTS, text("timer, lamp, name, gap")),
        (row_layout_key::COUNTER_KINDS, text("shell, tool")),
    ]));

    assert_eq!(read.parts(), [Timer, Lamp, Name, Gap]);
    assert_eq!(
        read.counter_kinds(),
        &kinds(&[ActivityKind::Shell, ActivityKind::Tool])
    );
}

#[test]
fn a_kind_added_after_the_file_was_written_is_not_counted_until_ticked() {
    let read = row_layout_from_settings(&settings(&[
        (
            row_layout_key::COUNTER_KINDS,
            text("shell,subagent,backgroundTask,compaction,advisor,tool"),
        ),
        (
            row_layout_key::PARTS,
            text("timer,lamp,agent,fault,name,gap,counters,context"),
        ),
    ]));

    assert!(!read.counter_kinds().contains(&ActivityKind::Elicitation));
    assert!(
        RowLayout::standard()
            .counter_kinds()
            .contains(&ActivityKind::Elicitation),
        "a fresh install counts it"
    );
}

#[test]
fn a_part_this_version_does_not_know_is_dropped() {
    let read = row_layout_from_settings(&settings(&[(
        row_layout_key::PARTS,
        text("timer,usageLimits,name,gap"),
    )]));

    assert_eq!(read.parts(), [Timer, Name, Gap]);
}

#[test]
fn a_template_written_by_the_window_is_the_one_read_back() {
    let chosen = RowLayout::new(&[Lamp, Name, Gap, Branch, Resources]).changing(RowLayoutChange {
        flexible: Some(Branch),
        counter_kinds: Some(kinds(&[ActivityKind::Shell])),
        name_style: Some(NameStyle::Title),
        context_style: Some(ContextStyle::Both),
        resource_style: Some(ResourceStyle::Processor),
        reserves_dismiss_column: Some(true),
        ..RowLayoutChange::default()
    });

    assert_eq!(
        row_layout_from_settings(&row_layout_settings(&chosen)),
        chosen
    );
}

// MARK: - RowListUpdateTests
//
// `testARowThatBecameDismissibleIsRebuiltWithoutAnEventOfItsOwn` compares two `HUDRowModel`s
// of one session a clock apart, and waits for that model to be ported. The rest compare any
// model with an identity; here it is a session and what its row draws.

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: String,
    title: String,
    working: bool,
}

fn row(index: usize, title: &str) -> Row {
    Row {
        id: format!("claude:session-{index}"),
        title: title.to_owned(),
        working: false,
    }
}

fn id(row: &Row) -> &str {
    &row.id
}

#[test]
fn an_event_about_one_session_rebuilds_only_that_row() {
    let quiet = row(0, "тихая");
    let busy = row(1, "шумная");
    let busy_working = Row {
        working: true,
        ..busy.clone()
    };

    let update = row_list_update(&[quiet.clone(), busy.clone()], &[quiet, busy_working], id);

    assert_eq!(update.rebuilt, [busy.id]);
    assert!(update.inserted.is_empty());
    assert!(update.removed.is_empty());
}

#[test]
fn a_session_that_left_is_removed_and_one_that_arrived_is_inserted() {
    let staying = row(0, "остаётся");
    let leaving = row(1, "уходит");
    let arriving = row(2, "приходит");

    let update = row_list_update(
        &[staying.clone(), leaving.clone()],
        &[staying, arriving.clone()],
        id,
    );

    assert_eq!(update.removed, [leaving.id]);
    assert_eq!(update.inserted, [arriving.id]);
    assert!(update.rebuilt.is_empty());
}

#[test]
fn a_reorder_keeps_every_row_and_states_the_new_order() {
    let first = row(0, "первая");
    let second = row(1, "вторая");

    let update = row_list_update(
        &[first.clone(), second.clone()],
        &[second.clone(), first.clone()],
        id,
    );

    assert!(update.rebuilt.is_empty());
    assert_eq!(update.order, [second.id, first.id]);
}

#[test]
fn an_identical_report_changes_nothing() {
    let rows = [row(0, "первая"), row(1, "вторая")];

    assert!(row_list_update(&rows, &rows, id).changes_nothing);
}

#[test]
fn a_reorder_is_a_change() {
    let first = row(0, "первая");
    let second = row(1, "вторая");

    assert!(
        !row_list_update(&[first.clone(), second.clone()], &[second, first], id).changes_nothing
    );
}

// MARK: - Only here: the template

#[test]
fn a_change_that_names_no_part_to_give_way_keeps_the_one_there_is() {
    let layout = with_flexible(&[Timer, Name, Branch, Gap], Branch);

    let changed = layout.changing(RowLayoutChange {
        name_style: Some(NameStyle::Title),
        ..RowLayoutChange::default()
    });

    assert_eq!(changed.flexible(), Some(Branch));
    assert_eq!(changed.name_style(), NameStyle::Title);
    assert_eq!(changed.parts(), layout.parts());
}

#[test]
fn a_change_goes_through_the_repairs() {
    let layout = with_flexible(&[Timer, Name, Branch, Gap], Branch);

    let changed = layout.changing(RowLayoutChange {
        parts: Some(vec![Timer, Name, Name]),
        ..RowLayoutChange::default()
    });

    assert_eq!(changed.parts(), [Timer, Name, Gap]);
    assert_eq!(changed.flexible(), Some(Name), "branch left the template");
}

#[test]
fn a_fresh_template_takes_the_first_of_every_style() {
    let layout = RowLayout::new(&[Lamp, Gap]);

    assert_eq!(layout.name_style(), NameStyle::Fallback);
    assert_eq!(layout.model_style(), ModelStyle::Plain);
    assert_eq!(layout.context_style(), ContextStyle::Percent);
    assert_eq!(layout.resource_style(), ResourceStyle::Memory);
    assert!(!layout.reserves_dismiss_column());
    assert_eq!(layout.counter_kinds(), &all_kinds());
    assert_eq!(layout.flexible(), None);
}

#[test]
fn only_the_text_the_agent_wrote_gives_way() {
    let giving: Vec<RowPart> = RowPart::ALL
        .into_iter()
        .filter(|part| part.can_give_way())
        .collect();

    assert_eq!(
        giving,
        [
            Name,
            RowPart::Project,
            Branch,
            RowPart::Model,
            RowPart::Thread
        ]
    );
}

// MARK: - Only here: reading the settings file

#[test]
fn without_a_readable_order_every_other_key_is_passed_over() {
    let others = [
        (row_layout_key::NAME_STYLE, text("title")),
        (row_layout_key::COUNTER_KINDS, text("shell")),
        (
            row_layout_key::RESERVES_DISMISS_COLUMN,
            JsonValue::Bool(true),
        ),
    ];
    for parts in [
        text("usageLimits"),
        text(""),
        text(" , "),
        JsonValue::Number(1.0),
    ] {
        let mut file = settings(&others);
        file.insert(row_layout_key::PARTS.to_owned(), parts.clone());

        assert_eq!(
            row_layout_from_settings(&file),
            RowLayout::standard(),
            "{parts:?}"
        );
    }
}

#[test]
fn counter_kinds_that_say_nothing_known_count_them_all() {
    for spelled in [
        text("usageLimits"),
        text(""),
        text(","),
        JsonValue::Bool(true),
    ] {
        let read = row_layout_from_settings(&settings(&[
            (row_layout_key::PARTS, text("counters,gap")),
            (row_layout_key::COUNTER_KINDS, spelled.clone()),
        ]));

        assert_eq!(read.counter_kinds(), &all_kinds(), "{spelled:?}");
    }
}

#[test]
fn only_the_pieces_of_a_list_are_trimmed() {
    let read = row_layout_from_settings(&settings(&[
        (row_layout_key::PARTS, text(",,timer,, name ,branch,gap,")),
        (row_layout_key::FLEXIBLE, text(" branch")),
        (row_layout_key::NAME_STYLE, text("title ")),
        (row_layout_key::MODEL_STYLE, text("effort")),
        (row_layout_key::CONTEXT_STYLE, text("Both")),
        (row_layout_key::RESOURCE_STYLE, text("processor")),
    ]));

    assert_eq!(read.parts(), [Timer, Name, Branch, Gap]);
    assert_eq!(
        read.flexible(),
        Some(Name),
        "the choice is matched as written"
    );
    assert_eq!(read.name_style(), NameStyle::Fallback);
    assert_eq!(read.model_style(), ModelStyle::Effort);
    assert_eq!(
        read.context_style(),
        ContextStyle::Percent,
        "spelled with case"
    );
    assert_eq!(read.resource_style(), ResourceStyle::Processor);
}

/// Foundation's `.whitespaces` as documented: the tab and the space separators, not a line
/// break. To be measured on a Mac, together with the zero-width space, which the documentation
/// does not settle and which is therefore not pinned here.
#[test]
fn a_piece_is_trimmed_of_spaces_and_tabs_but_not_of_line_breaks() {
    let read = row_layout_from_settings(&settings(&[(
        row_layout_key::PARTS,
        text("\ttimer\u{A0},\u{3000}lamp\u{2009},name\n,\rgap"),
    )]));

    assert_eq!(read.parts(), [Timer, Lamp, Gap]);
}

#[test]
fn only_a_boolean_holds_the_dismiss_column_open() {
    let read = |value: JsonValue| {
        row_layout_from_settings(&settings(&[
            (row_layout_key::PARTS, text("lamp,gap")),
            (row_layout_key::RESERVES_DISMISS_COLUMN, value),
        ]))
        .reserves_dismiss_column()
    };

    assert!(read(JsonValue::Bool(true)));
    assert!(!read(JsonValue::Bool(false)));
    assert!(!read(JsonValue::Number(1.0)));
    assert!(!read(text("true")));
}

// MARK: - Only here: writing the settings file

#[test]
fn the_standard_template_is_written_as_these_values() {
    assert_eq!(
        row_layout_settings(&RowLayout::standard()),
        settings(&[
            (
                row_layout_key::PARTS,
                text("timer,lamp,agent,fault,name,gap,counters,context"),
            ),
            (row_layout_key::FLEXIBLE, text("name")),
            (row_layout_key::NAME_STYLE, text("fallback")),
            (row_layout_key::MODEL_STYLE, text("plain")),
            (row_layout_key::CONTEXT_STYLE, text("percent")),
            (row_layout_key::RESOURCE_STYLE, text("memory")),
            (
                row_layout_key::COUNTER_KINDS,
                text("shell,subagent,backgroundTask,compaction,advisor,elicitation,tool"),
            ),
            (
                row_layout_key::RESERVES_DISMISS_COLUMN,
                JsonValue::Bool(false)
            ),
        ])
    );
}

#[test]
fn a_chosen_template_is_written_as_these_values() {
    let chosen = RowLayout::new(&[Lamp, Gap, Context]).changing(RowLayoutChange {
        counter_kinds: Some(kinds(&[ActivityKind::Tool, ActivityKind::Shell])),
        name_style: Some(NameStyle::Title),
        model_style: Some(ModelStyle::Effort),
        context_style: Some(ContextStyle::Tokens),
        resource_style: Some(ResourceStyle::Both),
        reserves_dismiss_column: Some(true),
        ..RowLayoutChange::default()
    });

    assert_eq!(
        row_layout_settings(&chosen),
        settings(&[
            (row_layout_key::PARTS, text("lamp,gap,context")),
            (row_layout_key::FLEXIBLE, text("")),
            (row_layout_key::NAME_STYLE, text("title")),
            (row_layout_key::MODEL_STYLE, text("effort")),
            (row_layout_key::CONTEXT_STYLE, text("tokens")),
            (row_layout_key::RESOURCE_STYLE, text("both")),
            (row_layout_key::COUNTER_KINDS, text("shell,tool")),
            (
                row_layout_key::RESERVES_DISMISS_COLUMN,
                JsonValue::Bool(true)
            ),
        ])
    );
}

// MARK: - Only here: the list of rows

#[test]
fn a_session_named_twice_in_the_old_list_is_compared_by_its_first_row() {
    let first = row(0, "первая");
    let copy = Row {
        title: "копия".to_owned(),
        ..first.clone()
    };

    let update = row_list_update(
        &[first.clone(), copy.clone()],
        std::slice::from_ref(&first),
        id,
    );

    assert!(
        update.rebuilt.is_empty(),
        "the first row is the one compared"
    );
    assert!(update.removed.is_empty() && update.inserted.is_empty());
    assert!(
        !update.changes_nothing,
        "the old order named the session twice"
    );
    assert_eq!(
        row_list_update(&[first.clone(), copy], &[], id).removed,
        [first.id.clone(), first.id],
        "each row of the old list goes"
    );
}

#[test]
fn a_rebuilt_row_and_an_inserted_one_are_each_a_change() {
    let first = row(0, "первая");
    let renamed = Row {
        title: "другое имя".to_owned(),
        ..first.clone()
    };

    assert!(!row_list_update(std::slice::from_ref(&first), &[renamed], id).changes_nothing);
    assert!(!row_list_update(&[], std::slice::from_ref(&first), id).changes_nothing);
    assert!(!row_list_update(std::slice::from_ref(&first), &[], id).changes_nothing);
    assert!(row_list_update::<Row>(&[], &[], id).changes_nothing);
}
