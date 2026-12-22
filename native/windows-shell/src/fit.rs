//! A row held to the width it is drawn at: the window measures the row's cells in its own type,
//! the core says what each of them gives up (`widget_fit`, ADR-0065), and the words that are cut
//! are cut here. Worked out in Rust rather than by the window's layout, which can only squeeze
//! one part and lets the rest run past the edge.

use std::collections::HashMap;

use agent_watch_core::widget_fit::{PieceFit, RowPiece, RowRoom, fit_row};
use agent_watch_core::widget_row::RowPart;

use crate::rows::{Cell, CellKind, Dismiss, RowView};
use crate::style::WidgetStyle;
use crate::ui::Widget;

/// The type a text is drawn in, as `ui/widget.slint` numbers it for measuring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    /// The name: larger and heavier.
    Name,
    /// Every other word and number.
    Words,
    /// The icon font.
    Symbol,
}

/// Answers how wide a text is in a face, in logical pixels.
pub type Measure<'a> = &'a mut dyn FnMut(&str, Face) -> f64;

/// Widths already measured. A row is fitted every second while it shows, and nearly always says
/// what it said a second ago.
#[derive(Default)]
pub struct Widths(HashMap<(String, Face, u32), f64>);

impl Widths {
    /// Far more texts than a list of rows says in a day; past it the store starts over.
    const MOST: usize = 4096;

    /// The width of `text` at a size, asked of `measure` once.
    pub fn of(
        &mut self,
        text: &str,
        face: Face,
        style: WidgetStyle,
        measure: impl FnOnce() -> f64,
    ) -> f64 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a size on offer in percent, between 50 and 200"
        )]
        let percent = (style.scale() * 100.0).round() as u32;
        let key = (text.to_owned(), face, percent);
        if let Some(width) = self.0.get(&key) {
            return *width;
        }
        if self.0.len() >= Self::MOST {
            self.0.clear();
        }
        let width = measure();
        self.0.insert(key, width);
        width
    }
}

/// `views` as they are drawn in rows `width` wide, measured by `widget` in its type.
pub fn fit_all(
    views: &[RowView],
    width: f64,
    style: WidgetStyle,
    widget: &Widget,
    widths: &mut Widths,
) -> Vec<RowView> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a size on offer, between a half and two"
    )]
    widget.set_measured_scale(style.scale() as f32);
    let mut measure = |text: &str, face: Face| {
        widths.of(text, face, style, || {
            widget.set_measured_face(match face {
                Face::Name => 0,
                Face::Words => 1,
                Face::Symbol => 2,
            });
            widget.set_measured_text(text.into());
            f64::from(widget.get_measured_width())
        })
    };
    views
        .iter()
        .map(|view| fitted(view, width, style, &mut measure))
        .collect()
}

/// `view` as it is drawn in a row `width` wide, from one margin of the row to the other.
pub fn fitted(view: &RowView, width: f64, style: WidgetStyle, measure: Measure<'_>) -> RowView {
    let end = match view.dismiss {
        Dismiss::Nothing => 0.0,
        Dismiss::HeldOpen | Dismiss::NotYet | Dismiss::Now => {
            style.dismiss_column() + style.row_spacing()
        }
    };
    let pieces: Vec<RowPiece> = view
        .cells
        .iter()
        .map(|cell| piece(cell, style, measure))
        .collect();
    let gives_way = view
        .cells
        .iter()
        .find(|cell| cell.flexible)
        .and_then(|cell| cell.part);
    let fits = fit_row(
        &pieces,
        gives_way,
        RowRoom {
            width: width - 2.0 * style.row_padding() - end,
            spacing: style.row_spacing(),
            comfortable: style.comfortable_words(),
            least: style.least_words(),
        },
    );
    let cells = view
        .cells
        .iter()
        .zip(fits)
        .filter_map(|(cell, fit)| match fit {
            PieceFit::Whole => Some(cell.clone()),
            PieceFit::Bare => Some(Cell {
                text: String::new(),
                widest: String::new(),
                ..cell.clone()
            }),
            PieceFit::Cut(room) => Some(Cell {
                text: shortened(&cell.text, room, &mut |text| measure(text, face(cell))),
                flexible: true,
                ..cell.clone()
            }),
            PieceFit::LeftOut => None,
        })
        .collect();
    RowView {
        cells,
        ..view.clone()
    }
}

fn face(cell: &Cell) -> Face {
    if cell.strong { Face::Name } else { Face::Words }
}

fn piece(cell: &Cell, style: WidgetStyle, measure: Measure<'_>) -> RowPiece {
    // A cell of no part is a drawing on a settings page and is never in a row.
    let part = cell.part.unwrap_or(RowPart::Gap);
    match cell.kind {
        CellKind::Text => RowPiece::new(part, measure(&cell.text, face(cell))),
        CellKind::Timer => RowPiece::new(part, style.timer()),
        CellKind::Lamp => RowPiece::new(part, style.lamp()),
        CellKind::Agent => RowPiece::new(part, style.logo()),
        CellKind::Gap => RowPiece::new(part, 0.0),
        CellKind::Symbol => {
            let symbol = measure(&cell.glyph, Face::Symbol);
            if cell.text.is_empty() {
                return RowPiece {
                    counts: cell.counts,
                    ..RowPiece::new(part, symbol)
                };
            }
            let figure = cell
                .widest
                .lines()
                .chain([cell.text.as_str()])
                .map(|line| measure(line, Face::Words))
                .fold(0.0, f64::max);
            let whole = symbol + style.symbol_gap() + figure;
            cell.counts.map_or_else(
                || RowPiece::new(part, whole),
                |kind| RowPiece::counter(kind, whole, symbol, cell.text == "1"),
            )
        }
    }
}

/// `text` cut to `room`: it loses its middle, as on macOS, while the end it keeps takes less than
/// half of the room, and else its end. The first letter always stays. A script whose letters join
/// or stand in for one another is left whole, and the window, which shapes it, cuts it.
fn shortened(text: &str, room: f64, width: &mut dyn FnMut(&str) -> f64) -> String {
    let joins = |character: char| matches!(character, '\u{590}'..='\u{1FFF}' | '\u{200D}' | '\u{A800}'..='\u{ABFF}' | '\u{FB1D}'..='\u{FEFC}');
    if text.chars().any(joins) {
        return text.to_owned();
    }
    if let Some((at, starts_word)) = ending(text) {
        let (head, end) = text.split_at(at);
        // Where a word starts, the space before it stays: the cut then reads as one.
        let end = format!("…{}{end}", if starts_word { " " } else { "" });
        if room > 2.0 * width(&end)
            && let Some(cut) = longest(head, &end, room, width)
        {
            return cut;
        }
    }
    longest(text, "…", room, width).unwrap_or_else(|| {
        let first = text.chars().next().map(String::from).unwrap_or_default();
        format!("{first}…")
    })
}

/// The longest beginning of `text` that fits into `room` with `end` after it.
fn longest(text: &str, end: &str, room: f64, width: &mut dyn FnMut(&str) -> f64) -> Option<String> {
    // Only before a letter, a digit, a space or plain punctuation: what else may follow a letter
    // can belong to it, as an accent or the second half of an emoji does.
    let ends: Vec<usize> = text
        .char_indices()
        .skip(1)
        .filter(|(_, next)| next.is_alphanumeric() || next.is_whitespace() || next.is_ascii())
        .map(|(at, _)| at)
        .collect();
    let said = |at: usize| format!("{}{end}", text[..at].trim_end());
    let fits = ends.partition_point(|&at| width(&said(at)) <= room);
    fits.checked_sub(1)
        .and_then(|last| ends.get(last))
        .map(|&at| said(at))
}

/// Where the end that stays begins, and whether a word starts there: near the last few
/// characters, at the start of a word where one is near. `None` for short words and where no
/// plain letter is near to start at.
fn ending(text: &str) -> Option<(usize, bool)> {
    const SHORTEST_CUT: usize = 16;
    /// How many characters may stay after the cut: from a word's start, and else.
    const WORDS: std::ops::RangeInclusive<usize> = 4..=14;
    const ENDING: usize = 8;
    let count = text.chars().count();
    if count < SHORTEST_CUT {
        return None;
    }
    // Each letter or digit, which starts a character of its own: where it is, how many
    // characters stay from it on, and whether it starts a word.
    let mut previous = ' ';
    let mut starts = Vec::new();
    for (index, (at, character)) in text.char_indices().enumerate() {
        if character.is_alphanumeric() {
            starts.push((at, count - index, previous.is_whitespace()));
        }
        previous = character;
    }
    starts
        .iter()
        .find(|(_, stay, is_word)| *is_word && WORDS.contains(stay))
        .or_else(|| starts.iter().find(|(_, stay, _)| *stay <= ENDING))
        .map(|(at, _, is_word)| (*at, *is_word))
}

#[cfg(test)]
mod tests {
    use agent_watch_core::session::ActivityKind;

    use super::*;

    /// Eight pixels a character, whatever the face.
    fn eight(text: &str, _: Face) -> f64 {
        text.chars().fold(0.0, |width, _| width + 8.0)
    }

    fn cut(text: &str, characters: u32) -> String {
        shortened(text, f64::from(characters) * 8.0, &mut |text| {
            eight(text, Face::Name)
        })
    }

    #[test]
    fn long_words_lose_their_middle_and_keep_a_words_start_after_the_cut() {
        let name = "Fix the flaky login test in staging";
        assert_eq!(cut(name, 28), "Fix the flaky lo… in staging");
        // No gap where the words before the cut end in a space.
        assert_eq!(cut(name, 26), "Fix the flaky… in staging");
        assert_eq!(
            cut("feature/reconcile-invoices", 20),
            "feature/rec…invoices"
        );
        assert_eq!(
            cut("Починить вход и выход из почты", 34),
            "Починить вход и… выход из почты"
        );
    }

    #[test]
    fn where_the_end_would_take_half_the_room_the_end_goes() {
        let name = "Fix the flaky login test in staging";
        assert_eq!(cut(name, 24), "Fix the flaky login tes…");
        assert_eq!(cut("Short name", 8), "Short n…");
        assert_eq!(cut("Rockets 🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀", 12), "Rockets…");
    }

    #[test]
    fn the_first_letter_stays_in_no_room_at_all() {
        assert_eq!(cut("Migrate billing to v2", 1), "M…");
        assert_eq!(cut("Migrate billing to v2", 0), "M…");
    }

    #[test]
    fn a_script_whose_letters_join_is_left_for_the_window_to_cut() {
        let name = "إصلاح اختبار تسجيل الدخول غير المستقر";
        assert_eq!(cut(name, 10), name);
    }

    fn cell(kind: CellKind, part: RowPart, text: &str) -> Cell {
        Cell {
            part: Some(part),
            ..Cell::new(kind, text, 0)
        }
    }

    /// A row at work: 24 + 12 + 15 for its fixed parts, a name of 26 letters, a branch and one
    /// command, two subagents.
    fn working(dismiss: Dismiss) -> RowView {
        let counter = |kind, text: &str| Cell {
            counts: Some(kind),
            glyph: "G".to_owned(),
            ..cell(CellKind::Symbol, RowPart::Counters, text)
        };
        RowView {
            id: "a".to_owned(),
            cells: vec![
                cell(CellKind::Timer, RowPart::Timer, "5s"),
                cell(CellKind::Lamp, RowPart::Lamp, ""),
                cell(CellKind::Agent, RowPart::Agent, ""),
                Cell {
                    flexible: true,
                    strong: true,
                    ..cell(CellKind::Text, RowPart::Name, "abcdefghijklmnopqrstuvwxyz")
                },
                cell(CellKind::Text, RowPart::Branch, "main"),
                cell(CellKind::Gap, RowPart::Gap, ""),
                counter(ActivityKind::Shell, "1"),
                counter(ActivityKind::Subagent, "2"),
            ],
            spoken: "a".to_owned(),
            dismiss,
            urgent: false,
        }
    }

    fn said(view: &RowView, width: f64) -> Vec<String> {
        fitted(view, width, WidgetStyle::STANDARD, &mut eight)
            .cells
            .iter()
            .filter(|cell| matches!(cell.kind, CellKind::Text | CellKind::Symbol))
            .map(|cell| format!("{}{}", cell.glyph, cell.text))
            .collect()
    }

    #[test]
    fn a_narrow_row_says_less_and_never_runs_past_its_width() {
        let view = working(Dismiss::Nothing);
        assert_eq!(
            said(&view, 392.0),
            ["abcdefghijklmnopqrstuvwxyz", "main", "G1", "G2"]
        );
        // The name first, then the number one, then the words beside it.
        assert_eq!(
            said(&view, 340.0),
            ["abcdefghijkl…stuvwxyz", "main", "G1", "G2"]
        );
        assert_eq!(said(&view, 270.0), ["abcdefghijkl…", "main", "G", "G2"]);
        assert_eq!(said(&view, 250.0), ["abcdefghijklmno…", "G", "G2"]);
        assert_eq!(said(&view, 200.0), ["abcdefgh…", "G", "G2"]);
    }

    /// The drawn row in every width a hand can give it: what is left fits, and the time, the lamp
    /// and the agent are there.
    #[test]
    fn at_every_width_the_row_fits() {
        for dismiss in [Dismiss::Nothing, Dismiss::Now] {
            let view = working(dismiss);
            for width in 184..400 {
                let width = f64::from(width);
                let style = WidgetStyle::STANDARD;
                let drawn = fitted(&view, width, style, &mut eight);
                let pieces = drawn
                    .cells
                    .iter()
                    .map(|cell| piece(cell, style, &mut eight).width)
                    .fold(0.0, |sum, width| sum + width + style.row_spacing());
                let end = if dismiss == Dismiss::Now {
                    style.dismiss_column() + style.row_spacing()
                } else {
                    0.0
                };
                let taken = pieces - style.row_spacing() + end + 2.0 * style.row_padding();
                assert!(taken <= width, "{taken} in {width}");
                assert_eq!(
                    drawn.cells.first().map(|cell| cell.kind),
                    Some(CellKind::Timer)
                );
            }
        }
    }
}
