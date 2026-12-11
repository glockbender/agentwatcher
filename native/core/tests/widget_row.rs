//! The widget's row: its template, how the settings file keeps it and what a new set of rows
//! changes in the list.
//!
//! The cases named as in Swift are `RowLayoutTests`, `RowLayoutStoreTests` and
//! `RowListUpdateTests`. The ones after them exist only here; the mutation check of
//! `docs/rust-core-widget.md` says which of them stand where no Swift case does.

use std::collections::{BTreeMap, BTreeSet};

mod support;

use agent_watch_core::freshness::DEFAULT_DISCONNECT_AFTER;
use agent_watch_core::json::JsonValue;
use agent_watch_core::session::ActivityKind;
use agent_watch_core::widget_row::{
    ContextStyle, ModelStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowModel,
    RowPart, can_measure_resources, is_app_thread, row_layout_from_settings, row_layout_key,
    row_layout_settings, row_list_update,
};
use agent_watch_core::{
    AgentSource, Moment, RowDismissal, SessionClientKind, SessionMode, SessionPhase,
    SessionSnapshot,
};
use support::{claude_session, session_at_index};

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
// Five cases compare any model with an identity; here it is a session and what its row draws.
// The sixth compares two row models of one session a clock apart.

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

/// Foundation's `.whitespaces`: the tab, the space separators and the zero-width space, and no
/// line break. Measured on macOS 27.2; `RowLayoutStoreTests` holds the same case.
#[test]
fn a_piece_is_trimmed_of_spaces_and_tabs_but_not_of_line_breaks() {
    let read = row_layout_from_settings(&settings(&[(
        row_layout_key::PARTS,
        text("\ttimer\u{A0},\u{3000}lamp\u{2009},\u{200B}agent,name\n,\rgap"),
    )]));

    assert_eq!(read.parts(), [Timer, Lamp, Agent, Gap]);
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

#[test]
fn a_row_that_became_dismissible_is_rebuilt_without_an_event_of_its_own() {
    let now = Moment::from_unix_seconds(1_000_000);
    let waiting = claude_session(SessionPhase::WaitingForUser, now);
    let before = RowModel::new(waiting.clone(), now, RowLayout::standard(), false);
    let after = RowModel::new(
        waiting,
        now.after(DEFAULT_DISCONNECT_AFTER),
        RowLayout::standard(),
        false,
    );

    assert_eq!(
        row_list_update(std::slice::from_ref(&before), &[after], RowModel::id).rebuilt,
        [before.id()]
    );
}

// MARK: - Only here: one row's model

fn named_session() -> SessionSnapshot {
    let mut session = claude_session(SessionPhase::Executing, Moment::from_unix_seconds(3_000));
    session.git_branch = Some("row-format".to_owned());
    session.agent_process_id = Some(4_242);
    session
}

#[test]
fn the_model_carries_what_the_part_that_gives_way_says() {
    let now = Moment::from_unix_seconds(3_000);
    let by_name = RowModel::new(named_session(), now, RowLayout::standard(), false);
    let by_branch = RowModel::new(
        named_session(),
        now,
        with_flexible(&[Name, Branch, Gap], Branch),
        false,
    );
    let fixed = RowModel::new(named_session(), now, RowLayout::new(&[Lamp, Gap]), false);

    assert_eq!(by_name.flexible_text(), Some("Session"));
    assert_eq!(by_branch.flexible_text(), Some("row-format"));
    assert_eq!(fixed.flexible_text(), None);
    assert_eq!(by_name.id(), "claude:session-0");
}

#[test]
fn a_changed_template_is_a_change_to_the_row_even_where_it_draws_the_same() {
    let now = Moment::from_unix_seconds(3_000);
    let one = RowModel::new(named_session(), now, RowLayout::standard(), false);
    let other = RowModel::new(
        named_session(),
        now,
        RowLayout::standard().changing(RowLayoutChange {
            context_style: Some(ContextStyle::Tokens),
            ..RowLayoutChange::default()
        }),
        false,
    );

    assert_eq!(one.flexible_text(), other.flexible_text());
    assert_eq!(
        row_list_update(std::slice::from_ref(&one), &[other], RowModel::id).rebuilt,
        [one.id()]
    );
}

#[test]
fn the_figures_are_drawn_only_while_watched_asked_for_and_measurable() {
    let now = Moment::from_unix_seconds(3_000);
    let with_figures = RowLayout::new(&[Name, Gap, Resources]);
    let shows = |session: SessionSnapshot, layout: &RowLayout, watching: bool| {
        RowModel::new(session, now, layout.clone(), watching).shows_resources()
    };

    assert!(shows(named_session(), &with_figures, true));
    assert!(
        !shows(named_session(), &with_figures, false),
        "watching is off"
    );
    assert!(
        !shows(named_session(), &RowLayout::standard(), true),
        "the template has no figures"
    );
    let mut unknown = named_session();
    unknown.agent_process_id = None;
    assert!(
        !shows(unknown, &with_figures, true),
        "no process to measure"
    );
}

#[test]
fn a_session_can_be_measured_while_open_and_with_a_process_or_as_an_app_thread() {
    let now = Moment::from_unix_seconds(3_000);
    let mut session = named_session();
    assert!(can_measure_resources(&session));

    session.phase = SessionPhase::SessionClosed;
    assert!(
        !can_measure_resources(&session),
        "a closed session has nothing running"
    );

    let mut viewed = claude_session(SessionPhase::Idle, now);
    viewed.viewer_process_id = Some(77);
    assert!(
        can_measure_resources(&viewed),
        "the terminal showing it is a root"
    );

    let mut thread = session_at_index(
        1,
        AgentSource::Codex,
        SessionMode::Unknown,
        SessionPhase::Idle,
        now,
    );
    thread.client_kind = Some(SessionClientKind::Desktop);
    assert!(is_app_thread(&thread));
    assert!(can_measure_resources(&thread));

    let mut closed_thread = thread.clone();
    closed_thread.phase = SessionPhase::SessionClosed;
    assert!(
        !can_measure_resources(&closed_thread),
        "a closed thread runs nothing either"
    );

    thread.client_kind = Some(SessionClientKind::Cli);
    assert!(
        !is_app_thread(&thread),
        "a terminal thread has a process of its own to find"
    );
    assert!(!can_measure_resources(&thread));

    thread.client_kind = Some(SessionClientKind::Desktop);
    thread.agent_process_id = Some(9);
    assert!(!is_app_thread(&thread), "a known process is its own");
    assert!(can_measure_resources(&thread));

    let mut claude_desktop = claude_session(SessionPhase::Idle, now);
    claude_desktop.client_kind = Some(SessionClientKind::Desktop);
    assert!(
        !is_app_thread(&claude_desktop),
        "only Codex runs threads inside an app"
    );
    assert!(!can_measure_resources(&claude_desktop));
}

#[test]
fn the_model_says_when_its_dismiss_button_works() {
    let now = Moment::from_unix_seconds(3_000);
    let mut completed = named_session();
    completed.phase = SessionPhase::Completed;

    let model = RowModel::new(completed.clone(), now, RowLayout::standard(), false);

    assert_eq!(
        model.dismissal(),
        RowDismissal::NotYet {
            at: now.after(DEFAULT_DISCONNECT_AFTER)
        }
    );
}

// MARK: - Against what Swift wrote: `Fixtures/RowLayout`

fn recorded(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Fixtures/RowLayout")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn recorded_settings(name: &str) -> BTreeMap<String, JsonValue> {
    agent_watch_core::settings_file::read_settings(&recorded(name)).unwrap()
}

/// The settings file Swift seeds on a first launch, and the one it writes once the Rows page
/// chose a template, are the values written here and read back as the same templates.
#[test]
fn the_settings_files_swift_wrote_are_the_ones_written_here() {
    let seeded = recorded_settings("seeded.json");
    assert_eq!(row_layout_settings(&RowLayout::standard()), seeded);
    assert_eq!(row_layout_from_settings(&seeded), RowLayout::standard());

    let chosen = RowLayout::new(&[Lamp, Name, Gap, Branch, Resources]).changing(RowLayoutChange {
        flexible: Some(Branch),
        counter_kinds: Some(kinds(&[ActivityKind::Shell, ActivityKind::Tool])),
        name_style: Some(NameStyle::Title),
        model_style: Some(ModelStyle::Effort),
        context_style: Some(ContextStyle::Both),
        resource_style: Some(ResourceStyle::Processor),
        reserves_dismiss_column: Some(true),
        ..RowLayoutChange::default()
    });
    let written = recorded_settings("chosen.json");
    assert_eq!(row_layout_settings(&chosen), written);
    assert_eq!(row_layout_from_settings(&written), chosen);
}

/// Every hand-written file Swift read gives the template it read, spelled as the file would
/// keep it. One case is the stated difference: a comma before a combining mark separates
/// pieces here and does not in Swift, which reads the line as graphemes.
#[test]
fn the_hand_written_files_swift_read_give_the_templates_it_read() {
    let reads: Vec<serde_json::Value> = serde_json::from_slice(&recorded("reads.json")).unwrap();
    assert_eq!(reads.len(), 20);
    for read in reads {
        let file: BTreeMap<String, JsonValue> =
            serde_json::from_value(read["settings"].clone()).unwrap();
        let swift = &read["layout"];
        let joined = |key: &str| {
            swift[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|piece| piece.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(",")
        };
        let style = |key: &str| text(swift[key].as_str().unwrap());
        let spelled = settings(&[
            (row_layout_key::PARTS, text(&joined("parts"))),
            (
                row_layout_key::FLEXIBLE,
                text(swift["flexible"].as_str().unwrap_or("")),
            ),
            (row_layout_key::COUNTER_KINDS, text(&joined("counterKinds"))),
            (row_layout_key::NAME_STYLE, style("nameStyle")),
            (row_layout_key::MODEL_STYLE, style("modelStyle")),
            (row_layout_key::CONTEXT_STYLE, style("contextStyle")),
            (row_layout_key::RESOURCE_STYLE, style("resourceStyle")),
            (
                row_layout_key::RESERVES_DISMISS_COLUMN,
                JsonValue::Bool(swift["reservesDismissColumn"].as_bool().unwrap()),
            ),
        ]);

        let here = row_layout_settings(&row_layout_from_settings(&file));

        if agent_watch_core::settings_file::string(&file, row_layout_key::PARTS)
            == Some("name,\u{301}project,gap")
        {
            assert_eq!(here[row_layout_key::PARTS], text("name,gap"));
            assert_eq!(spelled[row_layout_key::PARTS], text("gap"));
            continue;
        }
        assert_eq!(here, spelled, "{file:?}");
    }
}

/// A piece of a list loses, at both ends, exactly the characters `CharacterSet.whitespaces`
/// trimmed in Swift: the tab, the space separators and the zero-width space. Measured on
/// macOS 27.2 over every Unicode scalar.
#[test]
fn a_piece_loses_the_characters_swift_trimmed_and_no_other() {
    let trimmed: BTreeSet<u32> = serde_json::from_slice(&recorded("whitespaces.json")).unwrap();
    assert_eq!(trimmed.len(), 19);
    // The comma itself separates pieces rather than being trimmed from one.
    for character in (0..=0x10_FFFF)
        .filter_map(char::from_u32)
        .filter(|&character| character != ',')
    {
        let read = row_layout_from_settings(&settings(&[(
            row_layout_key::PARTS,
            text(&format!("{character}timer{character},gap")),
        )]));
        assert_eq!(
            read.parts() == [Timer, Gap],
            trimmed.contains(&u32::from(character)),
            "U+{:04X}",
            u32::from(character)
        );
    }
}
