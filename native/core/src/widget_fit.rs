//! What a row gives up when the widget is too narrow for it (ADR-0065).
//!
//! The template says which parts a row draws; how wide each is only the window knows, because it
//! owns the type. So the caller measures its pieces and asks here which of them stay, which keep
//! their symbol without the number, which words are cut and to what width. Nothing is measured
//! or drawn here.
//!
//! The order is one for every system, and symbols outlast words: the name is cut first, a counter
//! then loses the number one, the words that repeat what the card says go, and only then the
//! figures and the counters, the least telling first. The time, the lamp, the agent and a fault
//! are never given up, and the name is cut but never left out.

use crate::session::ActivityKind;
use crate::widget_row::RowPart;

/// One thing a row draws, as the caller measured it. The counters are a piece each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowPiece {
    pub part: RowPart,
    /// What a counter counts.
    pub counts: Option<ActivityKind>,
    /// How wide it is drawn whole.
    pub width: f64,
    /// How wide its symbol is without the number, for a counter that has both.
    pub bare: Option<f64>,
    /// Whether that number is one: the symbol alone then says the same.
    pub is_single: bool,
}

impl RowPiece {
    /// A piece that is drawn whole or not at all, or words that may be cut.
    pub const fn new(part: RowPart, width: f64) -> Self {
        Self {
            part,
            counts: None,
            width,
            bare: None,
            is_single: false,
        }
    }

    /// A counter of `kind`, `width` wide with its number and `bare` without it.
    pub const fn counter(kind: ActivityKind, width: f64, bare: f64, is_single: bool) -> Self {
        Self {
            part: RowPart::Counters,
            counts: Some(kind),
            width,
            bare: Some(bare),
            is_single,
        }
    }
}

/// The room a row has, in the unit the pieces are measured in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowRoom {
    /// From the row's first piece to its last; a `×` and the margins are already taken off.
    pub width: f64,
    /// Between two pieces.
    pub spacing: f64,
    /// The words that give way are left at least this much before other words stay beside them.
    pub comfortable: f64,
    /// And at least this much before a counter or a figure stays beside them.
    pub least: f64,
}

/// What becomes of one piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PieceFit {
    Whole,
    /// The symbol without its number.
    Bare,
    /// Words cut to this width.
    Cut(f64),
    LeftOut,
}

/// The words that go before any counter does, the first to go first.
const WORDS_GIVEN_UP: [RowPart; 5] = [
    RowPart::Thread,
    RowPart::Host,
    RowPart::Model,
    RowPart::Branch,
    RowPart::Project,
];

/// What goes once the words are gone, the least telling first. A tool runs in nearly every
/// working row, and the lamp says that already; a question to the person goes last.
const SYMBOLS_GIVEN_UP: [(RowPart, Option<ActivityKind>); 9] = [
    (RowPart::Resources, None),
    (RowPart::Counters, Some(ActivityKind::Tool)),
    (RowPart::Counters, Some(ActivityKind::Compaction)),
    (RowPart::Counters, Some(ActivityKind::Advisor)),
    (RowPart::Context, None),
    (RowPart::Counters, Some(ActivityKind::Shell)),
    (RowPart::Counters, Some(ActivityKind::BackgroundTask)),
    (RowPart::Counters, Some(ActivityKind::Subagent)),
    (RowPart::Counters, Some(ActivityKind::Elicitation)),
];

/// What becomes of each of `pieces`, which stand in the row's order. `gives_way` is the part the
/// template lets be cut (`RowLayout::flexible`).
pub fn fit_row(pieces: &[RowPiece], gives_way: Option<RowPart>, room: RowRoom) -> Vec<PieceFit> {
    let holds = |part: RowPart| pieces.iter().any(|piece| piece.part == part);
    // A part with nothing to say is not among the pieces; the name is then what is cut.
    let cut = gives_way
        .filter(|&part| holds(part))
        .or_else(|| holds(RowPart::Name).then_some(RowPart::Name));
    let mut row = Fitting {
        pieces,
        fits: vec![PieceFit::Whole; pieces.len()],
        cut,
        room,
    };
    row.give_up();
    row.cut_words();
    row.fits
}

struct Fitting<'a> {
    pieces: &'a [RowPiece],
    fits: Vec<PieceFit>,
    cut: Option<RowPart>,
    room: RowRoom,
}

impl Fitting<'_> {
    fn give_up(&mut self) {
        let RowRoom {
            comfortable, least, ..
        } = self.room;
        if self.holds_with(comfortable) {
            return;
        }
        self.make_bare(|piece| piece.is_single);
        for part in WORDS_GIVEN_UP {
            if self.holds_with(comfortable) {
                return;
            }
            if self.cut != Some(part) {
                self.leave_out(|piece| piece.part == part);
            }
        }
        if self.holds_with(least) {
            return;
        }
        // A chosen part that is not the name has no room even at its least: it goes before any
        // symbol does, and the name is cut from here on.
        let name = Some(RowPart::Name);
        if self.cut != name && self.pieces.iter().any(|piece| Some(piece.part) == name) {
            let given_up = self.cut;
            self.leave_out(|piece| Some(piece.part) == given_up);
            self.cut = name;
            if self.holds_with(least) {
                return;
            }
        }
        self.make_bare(|_| true);
        for (part, kind) in SYMBOLS_GIVEN_UP {
            if self.holds_with(least) {
                return;
            }
            self.leave_out(|piece| piece.part == part && piece.counts == kind);
        }
    }

    /// Whether the row holds while the words that give way get `words` of room, or all they need
    /// when that is less.
    fn holds_with(&self, words: f64) -> bool {
        let wanted = self.words_width().map_or(0.0, |width| width.min(words));
        wanted <= self.left_for_words()
    }

    /// How wide the words that give way are whole.
    fn words_width(&self) -> Option<f64> {
        self.pieces
            .iter()
            .find(|piece| Some(piece.part) == self.cut)
            .map(|piece| piece.width)
    }

    /// The room the other pieces leave; below zero when they do not fit themselves.
    fn left_for_words(&self) -> f64 {
        let mut taken = 0.0;
        let mut gaps = 0.0;
        for (piece, fit) in self.pieces.iter().zip(&self.fits) {
            let width = match fit {
                PieceFit::LeftOut => continue,
                PieceFit::Bare => piece.bare.unwrap_or(piece.width),
                PieceFit::Whole | PieceFit::Cut(_) => piece.width,
            };
            gaps += self.room.spacing;
            if Some(piece.part) != self.cut {
                taken += width;
            }
        }
        self.room.width - taken - (gaps - self.room.spacing).max(0.0)
    }

    fn make_bare(&mut self, goes: impl Fn(&RowPiece) -> bool) {
        for (piece, fit) in self.pieces.iter().zip(&mut self.fits) {
            if piece.bare.is_some() && goes(piece) {
                *fit = PieceFit::Bare;
            }
        }
    }

    fn leave_out(&mut self, goes: impl Fn(&RowPiece) -> bool) {
        for (piece, fit) in self.pieces.iter().zip(&mut self.fits) {
            if goes(piece) {
                *fit = PieceFit::LeftOut;
            }
        }
    }

    fn cut_words(&mut self) {
        let left = self.left_for_words().max(0.0);
        if self.words_width().is_none_or(|width| width <= left) {
            return;
        }
        for (piece, fit) in self.pieces.iter().zip(&mut self.fits) {
            if Some(piece.part) == self.cut {
                *fit = PieceFit::Cut(left);
            }
        }
    }
}
