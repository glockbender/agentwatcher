//! The settings window's Rows and Order pages, asked of templates and lists rather than of a
//! window.
//!
//! The cases named as in Swift are the cases of `RowLayoutSectionTests` and
//! `SessionOrderDemoTests`, and two of `SessionOrderPreviewTests`. Swift's cases of the Rows
//! page go through `SettingsModel`, which keeps the page's list beside the template; here
//! `RowsPage` keeps the two the way the model does, from the same functions. The step of the
//! demo is the theme's timing in Swift; here it is handed in. Whether the list plays while the
//! page is shown, and what is drawn, stay with the shell. The cases after them exist only here.

use std::collections::BTreeSet;
use std::time::Duration;

use agent_watch_core::settings_window::{
    ORDER_DEMO_SCRIPT, OrderDemo, activity_settings_name, block_explanation, block_title,
    choosing_variant, counter_kinds_title, counting, is_last_part, listed_parts, moving,
    order_explanation, order_title, part_appears_when, part_appears_when_briefly, part_note,
    part_settings_name, part_variant_titles, parts_from_listed, parts_switching, reordered,
    restore_order_defaults, row_layout_writes, sample_pair, synced_listed_parts, variant_index,
};
use agent_watch_core::widget_row::{
    ContextStyle, NameStyle, ResourceStyle, RowLayout, RowLayoutChange, RowPart,
    row_layout_from_settings, row_layout_key, row_layout_settings,
};
use agent_watch_core::widget_row_parts::drawn_parts;
use agent_watch_core::widget_settings::{session_block_order, session_order};
use agent_watch_core::{
    ActivityKind, JsonValue, SessionBlock, SessionOrder, SessionOrdering, SessionPhase,
};

const STEP: Duration = Duration::from_secs(2);

/// The Rows page as `SettingsModel` keeps it: the template, and the list in the order a person
/// arranged it.
struct RowsPage {
    layout: RowLayout,
    listed: Vec<RowPart>,
}

impl RowsPage {
    fn new() -> Self {
        let layout = RowLayout::standard();
        Self {
            listed: listed_parts(&layout),
            layout,
        }
    }

    fn set_layout(&mut self, layout: RowLayout) {
        self.layout = layout;
        self.listed = synced_listed_parts(&self.listed, &self.layout);
    }

    fn reorder(&mut self, listed: Vec<RowPart>) {
        let parts = parts_from_listed(&listed, &self.layout);
        self.listed = listed;
        self.set_layout(with_parts(&self.layout, parts));
    }

    fn switch(&mut self, part: RowPart, is_on: bool) {
        let parts = parts_switching(&self.listed, &self.layout, part, is_on);
        self.set_layout(with_parts(&self.layout, parts));
    }
}

fn with_parts(layout: &RowLayout, parts: Vec<RowPart>) -> RowLayout {
    layout.changing(RowLayoutChange {
        parts: Some(parts),
        ..RowLayoutChange::default()
    })
}

fn moved(listed: &[RowPart], part: RowPart, to: usize) -> Vec<RowPart> {
    let mut listed: Vec<RowPart> = listed.iter().copied().filter(|p| *p != part).collect();
    listed.insert(to, part);
    listed
}

#[test]
fn every_part_is_listed_once_with_the_rows_own_first() {
    let listed = listed_parts(&RowLayout::standard());

    assert_eq!(
        listed.iter().copied().collect::<BTreeSet<_>>(),
        RowPart::ALL.into_iter().collect::<BTreeSet<_>>()
    );
    assert_eq!(listed.len(), RowPart::ALL.len());
    assert_eq!(
        listed.get(..RowLayout::standard().parts().len()),
        Some(RowLayout::standard().parts())
    );
}

/// A part switched off, dragged into place and switched on stands where it was dragged: the
/// row keeps no place for a part it does not show, so the list the page shows does.
#[test]
fn switching_a_part_on_places_it_where_it_was_dragged() {
    let mut page = RowsPage::new();

    page.reorder(moved(&page.listed, RowPart::Branch, 1));
    assert_eq!(
        page.layout.parts(),
        RowLayout::standard().parts(),
        "a part switched off changes no row"
    );
    assert_eq!(
        page.listed.get(1),
        Some(&RowPart::Branch),
        "and keeps the place it was dragged to"
    );
    page.switch(RowPart::Branch, true);

    assert_eq!(page.layout.parts().get(1), Some(&RowPart::Branch));
    let others: Vec<RowPart> = page
        .layout
        .parts()
        .iter()
        .copied()
        .filter(|part| *part != RowPart::Branch)
        .collect();
    assert_eq!(others, RowLayout::standard().parts());
    assert_eq!(page.listed.get(1), Some(&RowPart::Branch));
}

#[test]
fn moving_a_part_earlier_is_stored() {
    let mut page = RowsPage::new();

    page.reorder(moved(&page.listed, RowPart::Context, 0));

    assert_eq!(page.layout.parts().first(), Some(&RowPart::Context));
}

/// The gap has no switch — it is where the row's right end starts — but moves like a part.
#[test]
fn the_gap_moves_but_stays_in_the_row() {
    let mut page = RowsPage::new();

    page.reorder(moved(&page.listed, RowPart::Gap, 1));

    assert_eq!(page.layout.parts().get(1), Some(&RowPart::Gap));
    assert!(page.layout.shows(RowPart::Gap));
}

#[test]
fn switching_a_counter_kind_off_is_stored() {
    let mut page = RowsPage::new();
    let kind = *page.layout.counter_kinds().first().expect("a counted kind");

    page.set_layout(counting(&page.layout, kind, false));

    assert!(!page.layout.counter_kinds().contains(&kind));
    page.set_layout(counting(&page.layout, kind, true));
    assert!(page.layout.counter_kinds().contains(&kind));
}

/// A row changed from outside the page is read again; Restore Defaults puts the list back with
/// it.
#[test]
fn the_list_follows_a_row_changed_elsewhere() {
    let mut page = RowsPage::new();
    page.set_layout(RowLayout::new(&[
        RowPart::Lamp,
        RowPart::Gap,
        RowPart::Timer,
    ]));

    assert_eq!(
        page.listed.get(..3),
        Some(&[RowPart::Lamp, RowPart::Gap, RowPart::Timer][..])
    );

    page.listed = listed_parts(&RowLayout::standard());
    page.set_layout(RowLayout::standard());

    assert_eq!(page.layout, RowLayout::standard());
    assert_eq!(page.listed, listed_parts(&RowLayout::standard()));
}

#[test]
fn switching_a_part_off_keeps_the_others_in_order() {
    let listed = listed_parts(&RowLayout::standard());

    let parts = parts_switching(&listed, &RowLayout::standard(), RowPart::Context, false);

    let expected: Vec<RowPart> = RowLayout::standard()
        .parts()
        .iter()
        .copied()
        .filter(|part| *part != RowPart::Context)
        .collect();
    assert_eq!(parts, expected);
}

#[test]
fn the_last_part_in_the_row_cannot_be_switched_off() {
    let layout = RowLayout::new(&[RowPart::Lamp, RowPart::Gap]);

    assert!(is_last_part(RowPart::Lamp, &layout));
    assert!(!is_last_part(RowPart::Lamp, &RowLayout::standard()));
}

/// Said beside the switch, not only on hover: when the part appears, and for the last one, why
/// its switch is greyed.
#[test]
fn every_part_says_when_it_appears_and_the_last_says_why_it_stays() {
    assert_eq!(
        part_note(RowPart::Branch, &RowLayout::standard(), true),
        "only in a git repo"
    );
    assert_eq!(
        part_note(
            RowPart::Lamp,
            &RowLayout::new(&[RowPart::Lamp, RowPart::Gap]),
            true
        ),
        "stays: a row has to draw something"
    );
}

#[test]
fn a_variant_choice_is_stored_for_its_part_alone() {
    let layout = choosing_variant(&RowLayout::standard(), 1, RowPart::Name);

    assert_eq!(layout.name_style(), NameStyle::Title);
    assert_eq!(layout.model_style(), RowLayout::standard().model_style());
    assert_eq!(variant_index(RowPart::Name, &layout), 1);
    assert_eq!(
        choosing_variant(&RowLayout::standard(), 2, RowPart::Context).context_style(),
        ContextStyle::Both
    );
}

#[test]
fn the_counter_menu_says_how_many_kinds_it_counts() {
    assert_eq!(
        counter_kinds_title(&ActivityKind::ALL.into_iter().collect()),
        "All kinds"
    );
    assert_eq!(
        counter_kinds_title(&BTreeSet::from([ActivityKind::Shell])),
        format!("1 of {} kinds", ActivityKind::ALL.len())
    );
}

/// Played forever, so the last step has to leave the list where the first began.
#[test]
fn the_script_ends_where_it_began() {
    let mut demo = OrderDemo::default();
    let start: Vec<SessionPhase> = demo.sessions().iter().map(|s| s.phase).collect();

    for _ in ORDER_DEMO_SCRIPT {
        demo.advance(STEP);
    }

    let end: Vec<SessionPhase> = demo.sessions().iter().map(|s| s.phase).collect();
    assert_eq!(end, start);
}

#[test]
fn every_step_changes_one_session() {
    let mut demo = OrderDemo::default();
    for step in 0..ORDER_DEMO_SCRIPT.len() {
        let before: Vec<SessionPhase> = demo.sessions().iter().map(|s| s.phase).collect();
        demo.advance(STEP);
        let changed = before
            .iter()
            .zip(demo.sessions().iter().map(|s| s.phase))
            .filter(|(before, after)| **before != *after)
            .count();
        assert_eq!(changed, 1, "step {step}");
    }
}

#[test]
fn every_block_has_something_in_it() {
    let demo = OrderDemo::default();

    let blocks: BTreeSet<&str> = demo
        .sessions()
        .iter()
        .map(|session| SessionBlock::of(session, demo.now()).name())
        .collect();

    assert_eq!(
        blocks,
        SessionBlock::ALL
            .into_iter()
            .map(SessionBlock::name)
            .collect()
    );
}

/// The animation is there to show rows moving. In the arrival order nothing moves by itself,
/// and the demo must show exactly that; in the two others something has to move.
#[test]
fn rows_move_in_the_orders_that_move_them_and_only_there() {
    for mode in SessionOrder::ALL {
        let mut demo = OrderDemo::default();
        let mut ordering = SessionOrdering::new();
        let mut orders: Vec<Vec<String>> = Vec::new();
        for _ in 0..=ORDER_DEMO_SCRIPT.len() {
            orders.push(
                ordering
                    .order(
                        demo.sessions(),
                        mode,
                        &SessionBlock::DEFAULT_ORDER,
                        demo.now(),
                    )
                    .into_iter()
                    .map(|session| session.id().to_owned())
                    .collect(),
            );
            demo.advance(STEP);
        }
        let moves = orders
            .iter()
            .zip(orders.iter().skip(1))
            .filter(|(before, after)| before != after)
            .count();
        match mode {
            SessionOrder::Arrival => {
                assert_eq!(moves, 0, "a row moved in the arrival order");
                assert!(!OrderDemo::plays(mode));
            }
            SessionOrder::RecentActivity | SessionOrder::Attention => {
                assert!(OrderDemo::plays(mode));
                assert!(moves > 2, "{mode:?} shows too little to be worth playing");
            }
            SessionOrder::Blocks => {
                // Shown as the builder instead: its rows move only when a person moves a block.
                assert!(!OrderDemo::plays(mode));
                assert!(moves > 0);
            }
        }
    }
}

#[test]
fn every_order_is_offered_with_what_it_does() {
    let titles: BTreeSet<&str> = SessionOrder::ALL.into_iter().map(order_title).collect();
    assert_eq!(titles.len(), SessionOrder::ALL.len());
    for order in SessionOrder::ALL {
        assert!(!order_explanation(order).is_empty(), "{order:?}");
    }
}

#[test]
fn the_reset_puts_back_the_arrival_order_and_the_first_block_order() {
    let mut settings = std::collections::BTreeMap::from([
        ("sessionOrder".to_owned(), JsonValue::string("blocks")),
        (
            "sessionBlockOrder".to_owned(),
            JsonValue::Array(
                ["closed", "broken", "inactive", "active"]
                    .into_iter()
                    .map(JsonValue::string)
                    .collect(),
            ),
        ),
    ]);

    for write in restore_order_defaults() {
        settings.insert(write.key.to_owned(), write.value);
    }

    assert_eq!(session_order(&settings), SessionOrder::Arrival);
    assert_eq!(session_block_order(&settings), SessionBlock::DEFAULT_ORDER);
}

// MARK: - Only here

/// While nothing is watched the figures part stays switchable — it is the template, and a person
/// may arrange it first — but says why a row draws nothing there.
#[test]
fn the_figures_say_they_are_off_while_nothing_is_watched() {
    let layout = RowLayout::standard();

    assert_eq!(
        part_note(RowPart::Resources, &layout, false),
        "off: turn on watching in Resources"
    );
    assert_eq!(
        part_note(RowPart::Resources, &layout, true),
        "while its process runs"
    );
    assert_eq!(
        part_note(RowPart::Branch, &layout, false),
        "only in a git repo"
    );
}

/// Every part is named and says when it appears, and no two share a name: a copied line would
/// read as the same part listed twice.
#[test]
fn every_part_is_named_and_says_when_it_appears() {
    let names: BTreeSet<&str> = RowPart::ALL.into_iter().map(part_settings_name).collect();
    assert_eq!(names.len(), RowPart::ALL.len());
    for part in RowPart::ALL {
        assert!(!part_appears_when(part).is_empty(), "{part:?}");
        assert!(!part_appears_when_briefly(part).is_empty(), "{part:?}");
    }
    let kinds: BTreeSet<&str> = ActivityKind::ALL
        .into_iter()
        .map(activity_settings_name)
        .collect();
    assert_eq!(kinds.len(), ActivityKind::ALL.len());
    assert_eq!(activity_settings_name(ActivityKind::Tool), "Tool calls");
}

/// Each variant on offer is the one the template then reports, and an index past the end is
/// the last variant. A part with nothing to choose changes nothing.
#[test]
fn every_variant_on_offer_is_the_one_chosen() {
    for part in RowPart::ALL {
        let titles = part_variant_titles(part);
        for index in 0..titles.len() {
            let layout = choosing_variant(&RowLayout::standard(), index, part);
            assert_eq!(variant_index(part, &layout), index, "{part:?} {index}");
        }
        if titles.is_empty() {
            assert_eq!(
                choosing_variant(&RowLayout::standard(), 1, part),
                RowLayout::standard(),
                "{part:?}"
            );
        }
    }
    assert_eq!(
        choosing_variant(&RowLayout::standard(), 9, RowPart::Resources).resource_style(),
        ResourceStyle::Both
    );
    assert_eq!(
        part_variant_titles(RowPart::Context),
        ["Percent", "Tokens", "Percent · tokens"]
    );
}

/// A part not in the row is never the last one: only a part the row shows can be the one it has
/// to keep.
#[test]
fn a_part_switched_off_is_never_the_last() {
    let layout = RowLayout::new(&[RowPart::Lamp, RowPart::Gap]);

    assert!(!is_last_part(RowPart::Branch, &layout));
    assert_eq!(
        part_note(RowPart::Branch, &layout, true),
        "only in a git repo"
    );
}

/// Choosing a variant of one part leaves every other part's style as it was.
#[test]
fn a_variant_changes_its_own_part_only() {
    let standard = RowLayout::standard();
    for part in [
        RowPart::Name,
        RowPart::Model,
        RowPart::Context,
        RowPart::Resources,
    ] {
        let chosen = choosing_variant(&standard, 1, part);
        for other in [
            RowPart::Name,
            RowPart::Model,
            RowPart::Context,
            RowPart::Resources,
        ] {
            if other != part {
                assert_eq!(
                    variant_index(other, &chosen),
                    variant_index(other, &standard),
                    "choosing {part:?} changed {other:?}"
                );
            }
        }
    }
}

/// The made-up list holds both agents, and a session opened and never used — which an order
/// places with the inactive ones.
#[test]
fn the_made_up_list_holds_both_agents_and_a_session_never_used() {
    let demo = OrderDemo::default();

    let sources: BTreeSet<&str> = demo
        .sessions()
        .iter()
        .map(|session| session.source().name())
        .collect();
    assert_eq!(sources, BTreeSet::from(["claude", "codex"]));
    let never_used = demo
        .sessions()
        .iter()
        .find(|session| session.title.is_none())
        .expect("a session never named");
    assert_eq!(never_used.worked_once, Some(false));
    assert_eq!(
        SessionBlock::of(never_used, demo.now()),
        SessionBlock::Inactive
    );
}

/// The list kept while the row agrees with it: the switched-off parts stay where a drag put
/// them.
#[test]
fn the_list_is_kept_while_the_row_agrees_with_it() {
    let layout = RowLayout::standard();
    let listed = moved(&listed_parts(&layout), RowPart::Branch, 0);

    assert_eq!(synced_listed_parts(&listed, &layout), listed);
    assert_eq!(synced_listed_parts(&[], &layout), listed_parts(&layout));
}

/// Each step moves the demo's clock by the step it is given, and the session it changes is the
/// one heard from last; one that works is marked as having worked.
#[test]
fn a_step_moves_the_clock_and_marks_who_changed() {
    let mut demo = OrderDemo::default();
    let start = demo.now();

    demo.advance(STEP);

    assert_eq!(demo.now().elapsed_since(start), Some(STEP));
    let changed = demo.sessions().get(2).expect("the third session");
    assert_eq!(changed.phase, SessionPhase::Executing);
    assert_eq!(changed.last_observed_at, demo.now());
    assert_eq!(changed.worked_once, Some(true));
    assert_eq!(block_title(SessionBlock::Inactive), "Inactive");
    assert_eq!(block_explanation(SessionBlock::Closed), "finished");
}

#[test]
fn the_sample_session_has_something_for_every_part() {
    let standard = RowLayout::standard();
    let every = listed_parts(&standard);
    let layout = with_parts(&standard, every.clone());
    for (sample, _) in sample_pair() {
        assert_eq!(drawn_parts(&sample, &layout, true), every);
    }
}

#[test]
fn the_sample_pair_is_one_session_at_work_and_finished_with_the_x_on_the_finished_one() {
    let [(working, working_offers), (finished, finished_offers)] = sample_pair();
    assert_eq!(working.phase, SessionPhase::Executing);
    assert_eq!(finished.phase, SessionPhase::Completed);
    assert!(!working_offers);
    assert!(finished_offers);
    assert_eq!(working.title, finished.title);
    assert_eq!(working.source(), finished.source());
}

/// A change on the Rows page writes the whole template at once, every key the file keeps it
/// under, and the file read back holds that template.
#[test]
fn the_template_is_written_whole_and_reads_back() {
    let layout = choosing_variant(
        &with_parts(
            &RowLayout::standard(),
            vec![
                RowPart::Branch,
                RowPart::Name,
                RowPart::Gap,
                RowPart::Context,
            ],
        ),
        2,
        RowPart::Context,
    );
    let writes = row_layout_writes(&layout);
    let keys: Vec<&str> = writes.iter().map(|write| write.key).collect();
    assert_eq!(keys, row_layout_key::ALL);
    assert_eq!(writes.len(), row_layout_settings(&layout).len());
    let file = writes
        .into_iter()
        .map(|write| (write.key.to_owned(), write.value))
        .collect();
    assert_eq!(row_layout_from_settings(&file), layout);
}

/// A drag takes the item out and puts it back where it was dropped, down the list or up it; a
/// drop past the end is the end, and a drag from nowhere changes nothing.
#[test]
fn a_drag_moves_one_item_down_or_up() {
    let list = ['a', 'b', 'c', 'd'];
    assert_eq!(moving(&list, 0, 2), Some(vec!['b', 'c', 'a', 'd']));
    assert_eq!(moving(&list, 3, 1), Some(vec!['a', 'd', 'b', 'c']));
    assert_eq!(moving(&list, 1, 1), Some(list.to_vec()));
    assert_eq!(moving(&list, 1, 9), Some(vec!['a', 'c', 'd', 'b']));
    assert_eq!(moving(&list, 4, 0), None);
}

/// Dragging a part reorders the row as the list now reads, the parts switched off left out.
#[test]
fn a_dragged_part_reorders_the_row() {
    let layout = RowLayout::standard();
    let listed = listed_parts(&layout);
    let from = listed
        .iter()
        .position(|part| *part == RowPart::Context)
        .expect("listed");
    let listed = moving(&listed, from, 0).expect("moved");
    assert_eq!(
        reordered(&listed, &layout).parts().first(),
        Some(&RowPart::Context)
    );
    let branch = listed
        .iter()
        .position(|part| *part == RowPart::Branch)
        .expect("listed");
    let listed = moving(&listed, branch, 1).expect("moved");
    let row = reordered(&listed, &layout);
    assert!(!row.shows(RowPart::Branch), "a part switched off stays off");
    assert_eq!(row.parts().first(), Some(&RowPart::Context));
}
