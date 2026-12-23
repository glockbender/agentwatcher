//! What a narrow row gives up, by the core's one order (ADR-0065). Widths are round numbers: a
//! gap of 6 between pieces, a name of 200, a symbol of 13 that is 23 wide with its number.

use agent_watch_core::session::ActivityKind;
use agent_watch_core::widget_fit::{PieceFit, RowPiece, RowRoom, fit_row};
use agent_watch_core::widget_row::RowPart;

use PieceFit::{Bare, Cut, LeftOut, Whole};

fn room(width: f64) -> RowRoom {
    RowRoom {
        width,
        spacing: 6.0,
        comfortable: 104.0,
        least: 52.0,
    }
}

fn counter(kind: ActivityKind, is_single: bool) -> RowPiece {
    RowPiece::counter(kind, 23.0, 13.0, is_single)
}

/// A name of 200 with a branch of 80, a gap, one command, two subagents, one tool and the
/// context: 200 + 80 + 3 * 23 + 40 and six gaps make 425.
fn busy() -> Vec<RowPiece> {
    vec![
        RowPiece::new(RowPart::Name, 200.0),
        RowPiece::new(RowPart::Branch, 80.0),
        RowPiece::new(RowPart::Gap, 0.0),
        counter(ActivityKind::Shell, true),
        counter(ActivityKind::Subagent, false),
        counter(ActivityKind::Tool, true),
        RowPiece::new(RowPart::Context, 40.0),
    ]
}

fn fit(pieces: &[RowPiece], width: f64) -> Vec<PieceFit> {
    fit_row(pieces, Some(RowPart::Name), room(width))
}

#[test]
fn a_row_with_room_keeps_everything() {
    assert_eq!(fit(&busy(), 425.0), [Whole; 7]);
}

#[test]
fn the_name_is_cut_before_anything_else_goes() {
    let fits = fit(&busy(), 329.0);
    assert_eq!(fits, [Cut(104.0), Whole, Whole, Whole, Whole, Whole, Whole]);
}

#[test]
fn a_number_one_goes_before_a_word_and_a_larger_number_stays() {
    let fits = fit(&busy(), 328.0);
    assert_eq!(fits, [Cut(123.0), Whole, Whole, Bare, Whole, Bare, Whole]);
}

#[test]
fn words_beside_the_name_go_before_a_symbol_does() {
    let fits = fit(&busy(), 300.0);
    assert_eq!(fits, [Cut(181.0), LeftOut, Whole, Bare, Whole, Bare, Whole]);
}

#[test]
fn symbols_go_from_the_least_telling_and_a_subagent_outlasts_the_context() {
    // The gap, the bare symbols, the context and five gaps take 109: the name keeps its least.
    let fits = fit(&busy(), 161.0);
    assert_eq!(fits, [Cut(52.0), LeftOut, Whole, Bare, Bare, Bare, Whole]);
    // A pixel less, and the tool goes; then the context; then the command.
    let fits = fit(&busy(), 160.0);
    assert_eq!(
        fits,
        [Cut(70.0), LeftOut, Whole, Bare, Bare, LeftOut, Whole]
    );
    let fits = fit(&busy(), 120.0);
    assert_eq!(
        fits,
        [Cut(76.0), LeftOut, Whole, Bare, Bare, LeftOut, LeftOut]
    );
    let fits = fit(&busy(), 80.0);
    assert_eq!(
        fits,
        [Cut(55.0), LeftOut, Whole, LeftOut, Bare, LeftOut, LeftOut]
    );
}

#[test]
fn a_short_name_needs_no_more_than_itself() {
    let mut pieces = busy();
    pieces[0].width = 30.0;
    // 30 + 80 + 69 + 40 + 36.
    assert_eq!(fit(&pieces, 255.0), [Whole; 7]);
}

#[test]
fn the_time_the_lamp_the_agent_and_a_fault_are_never_given_up() {
    let pieces = [
        RowPiece::new(RowPart::Timer, 24.0),
        RowPiece::new(RowPart::Lamp, 12.0),
        RowPiece::new(RowPart::Agent, 15.0),
        RowPiece::new(RowPart::Fault, 13.0),
        RowPiece::new(RowPart::Name, 200.0),
        RowPiece::new(RowPart::Gap, 0.0),
    ];
    let fits = fit(&pieces, 10.0);
    assert_eq!(fits, [Whole, Whole, Whole, Whole, Cut(0.0), Whole]);
}

#[test]
fn another_part_that_gives_way_is_cut_and_then_leaves_the_rest_to_the_name() {
    let pieces = [
        RowPiece::new(RowPart::Name, 200.0),
        RowPiece::new(RowPart::Project, 150.0),
        RowPiece::new(RowPart::Gap, 0.0),
    ];
    let fit = |width: f64| fit_row(&pieces, Some(RowPart::Project), room(width));
    assert_eq!(fit(320.0), [Whole, Cut(108.0), Whole]);
    assert_eq!(fit(264.0), [Whole, Cut(52.0), Whole]);
    assert_eq!(fit(263.0), [Whole, LeftOut, Whole]);
    assert_eq!(fit(150.0), [Cut(144.0), LeftOut, Whole]);
}

/// The project goes before the question to the person does: with it gone there is room for the
/// question, and dropping both would hide it for nothing.
#[test]
fn another_part_that_gives_way_goes_before_a_symbol_does() {
    let pieces = [
        RowPiece::new(RowPart::Name, 200.0),
        RowPiece::new(RowPart::Project, 150.0),
        RowPiece::new(RowPart::Gap, 0.0),
        counter(ActivityKind::Elicitation, false),
    ];
    let fit = |width: f64| fit_row(&pieces, Some(RowPart::Project), room(width));
    assert_eq!(fit(293.0), [Whole, Cut(52.0), Whole, Whole]);
    assert_eq!(fit(292.0), [Whole, LeftOut, Whole, Whole]);
    assert_eq!(fit(263.0), [Whole, LeftOut, Whole, Whole]);
    assert_eq!(fit(87.0), [Cut(52.0), LeftOut, Whole, Whole]);
    assert_eq!(fit(86.0), [Cut(61.0), LeftOut, Whole, Bare]);
}

#[test]
fn a_part_that_gives_way_with_nothing_to_say_leaves_the_cut_to_the_name() {
    let pieces = [
        RowPiece::new(RowPart::Name, 200.0),
        RowPiece::new(RowPart::Gap, 0.0),
    ];
    let fits = fit_row(&pieces, Some(RowPart::Thread), room(100.0));
    assert_eq!(fits, [Cut(94.0), Whole]);
}

#[test]
fn a_row_without_words_gives_up_its_symbols_only() {
    let pieces = [
        RowPiece::new(RowPart::Lamp, 12.0),
        RowPiece::new(RowPart::Gap, 0.0),
        counter(ActivityKind::Tool, true),
        counter(ActivityKind::Elicitation, true),
    ];
    assert_eq!(
        fit_row(&pieces, None, room(56.0)),
        [Whole, Whole, Bare, Bare]
    );
    assert_eq!(
        fit_row(&pieces, None, room(40.0)),
        [Whole, Whole, LeftOut, Bare]
    );
}
