//! What text from outside may reach a row as.
//!
//! A session's title is written by a model, a project name is taken from a working directory,
//! and both arrive over a channel that anything running as this user can write to — or out of a
//! transcript, which is a file on disk. One rule for every way in: hostile or malformed text
//! reaches the widget neither as layout nor as an unbounded string.

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::wire::SessionDescription;

/// The longest a session's title is kept.
pub const MAXIMUM_SESSION_TITLE_LENGTH: usize = 120;
/// A directory name and a branch name are both short by nature, and a long one is a sign of
/// something other than a directory or a branch.
pub const MAXIMUM_SHORT_FIELD_LENGTH: usize = 60;
/// Above any number of background tasks a session plausibly has, and far below a number that
/// would cost anything to hold. A session runs a handful; a list longer than this is not a
/// session reporting itself.
pub const MAXIMUM_BACKGROUND_TASK_COUNT: usize = 32;

/// Foundation's `CharacterSet.whitespacesAndNewlines`: the tab, the line breaks from U+000A to
/// U+000D, U+0085, the Unicode separators (categories Zs, Zl and Zp) — and the zero width space,
/// U+200B, which the documentation leaves out. Measured on macOS 27.2 over every code point; the
/// byte order mark, U+FEFF, is not in it.
const fn is_space_or_line_break(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{85}'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200B}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// Whether two texts are one text once both are decomposed, as Swift's `String ==` holds them.
pub(crate) fn canonically_equal(left: &str, right: &str) -> bool {
    left == right || left.nfd().eq(right.nfd())
}

/// What orders texts as Swift's `String <` does: by the code points of their composed form,
/// so canonically equal spellings sort as one (measured on macOS 27.2: `Cafez` < `Caféa` <
/// `Cafe\u{301}z`, `e\u{301}` < `éb`).
pub(crate) fn canonical_order_key(text: &str) -> String {
    text.nfc().collect()
}

/// `text` without the spaces and line breaks around it, as Swift's
/// `trimmingCharacters(in: .whitespacesAndNewlines)` leaves it.
pub(crate) fn trimmed(text: &str) -> &str {
    text.trim_matches(is_space_or_line_break)
}

/// Whether `needle` appears in `haystack` with case ignored, as Swift's
/// `localizedCaseInsensitiveContains` finds it with English as the system language. Measured on
/// macOS 27.2 (`Fixtures/Search/contains.json`):
///
/// - case folds through the capital: `ß` and `ẞ` find `ss`, `ﬁ` finds `fi`, `ſ` finds `s`, `µ`
///   finds `μ`, final `ς` is `σ`; the dotless `ı`, the narrow Cyrillic letters `ᲀ`–`ᲈ` and the
///   iota subscript keep their own form;
/// - canonically equal spellings are one: a composed letter and its decomposed spelling (`й`,
///   `ё`, `é`), and accents written in either order;
/// - a match starts and ends where a character of the text as written does, never inside what
///   one folds or decomposes to (`stras` is not in `Straße`, `하` not in `한`, an accent alone not
///   in a composed `é`);
/// - a match never ends just before a combining mark, a variation selector or a skin tone (`e`
///   is not in a decomposed `é`, nor `i` in `İ`, nor `⚠` in `⚠️`, nor `👍` in `👍🏽`), though it
///   may end inside a flag, a family joined by zero-width joiners or a CRLF pair;
/// - an empty needle is in nothing.
///
/// Swift answers otherwise in a few odd cases the fixture lists: it finds `1` in `①` and in the
/// keycap `1️⃣` (though not `#` in `#️⃣`), and folds a lone iota subscript to `ι`.
pub fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        return haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()));
    }
    let mut folded_needle = String::with_capacity(needle.len());
    for character in needle.nfd() {
        fold_into(&mut folded_needle, character);
    }
    if folded_needle.is_empty() {
        return false;
    }
    let (text, starts, ends) = folded_with_boundaries(haystack);
    starts.iter().any(|&start| {
        text.get(start..)
            .is_some_and(|rest| rest.starts_with(&folded_needle))
            && ends.binary_search(&(start + folded_needle.len())).is_ok()
    })
}

/// The text decomposed and folded, with the offsets in it where a match may start and where it
/// may end.
///
/// The text goes a canonical segment at a time — a character that combines with nothing before
/// it, and the combining marks after it. Each character of a segment is decomposed on its own,
/// so a match can start or end between the characters as written; a segment whose marks
/// decomposition puts in another order is one unit, so accents written in either order compare
/// alike.
fn folded_with_boundaries(haystack: &str) -> (String, Vec<usize>, Vec<usize>) {
    use unicode_normalization::char::{canonical_combining_class, decompose_canonical};

    let mut segments: Vec<Vec<char>> = Vec::new();
    for character in haystack.chars() {
        match segments.last_mut() {
            Some(segment) if canonical_combining_class(character) != 0 => segment.push(character),
            _ => segments.push(vec![character]),
        }
    }
    let mut text = String::with_capacity(haystack.len());
    let mut starts = Vec::with_capacity(haystack.len());
    let mut ends = Vec::with_capacity(haystack.len());
    for (position, segment) in segments.iter().enumerate() {
        let mut pieces = Vec::with_capacity(segment.len());
        for &character in segment {
            let mut piece = Vec::new();
            decompose_canonical(character, |part| piece.push(part));
            pieces.push(piece);
        }
        let in_order = segment.len() == 1 || {
            let decomposed: Vec<char> = segment.iter().collect::<String>().nfd().collect();
            let same = decomposed.iter().eq(pieces.iter().flatten());
            if !same {
                pieces = vec![decomposed];
            }
            same
        };
        let after_segment = segments.get(position + 1).and_then(|next| next.first());
        let count = pieces.len();
        for (index, unit) in pieces.into_iter().enumerate() {
            starts.push(text.len());
            for character in unit {
                fold_into(&mut text, character);
            }
            let next = if in_order && index + 1 < count {
                segment.get(index + 1)
            } else {
                after_segment
            };
            if !next.is_some_and(|&character| extends(character)) {
                ends.push(text.len());
            }
        }
    }
    (text, starts, ends)
}

/// A decomposed character with its case folded as Foundation folds it: lowercased, then
/// capitalized and lowercased again, which spells `ß`, `ẞ` and the ligatures out (`ss`, `fi`)
/// and brings `ſ`, `µ`, final `ς` and the Greek letter variants to their plain letter. Measured
/// on macOS 27.2: the dotless `ı`, the narrow Cyrillic letters U+1C80–U+1C88 and the iota
/// subscript are left as they are.
fn fold_into(out: &mut String, character: char) {
    use unicode_normalization::char::decompose_canonical;

    if character == 'ı' || character == '\u{345}' || ('\u{1C80}'..='\u{1C88}').contains(&character)
    {
        out.push(character);
        return;
    }
    for lower in character.to_lowercase() {
        for capital in lower.to_uppercase() {
            for folded in capital.to_lowercase() {
                decompose_canonical(folded, |part| out.push(part));
            }
        }
    }
}

/// A character that belongs to the one before it, so that a match cannot end in front of it: a
/// combining mark (a variation selector among them), or a skin tone.
fn extends(character: char) -> bool {
    unicode_normalization::char::is_combining_mark(character)
        || ('\u{1F3FB}'..='\u{1F3FF}').contains(&character)
}

/// U+202A–202E and U+2066–2069: the embeddings, overrides and isolates.
fn is_bidirectional_control(character: char) -> bool {
    matches!(character, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The text with nothing in it that lays a row out, no longer than `limit`, or `None` when
/// nothing is left.
///
/// True control characters are dropped, and so are the bidirectional overrides and isolates.
/// Not every format character: the zero-width joiner is one, and removing it would split a
/// composed emoji into pieces. The overrides are separable from it and are the ones that can
/// make a label read backwards.
///
/// The limit counts what a person sees as one character — an extended grapheme cluster, as the
/// Swift app's `String` counts it — so a flag, a composed emoji or a letter written with a
/// separate accent is kept whole or not at all, and a title read from a hook and the same title
/// read from a transcript are cut alike.
pub fn sanitized_text(raw: Option<&str>, limit: usize) -> Option<String> {
    let without_controls: String = raw?
        .chars()
        .map(|character| {
            if character.is_control() || is_bidirectional_control(character) {
                ' '
            } else {
                character
            }
        })
        .collect();
    // Runs of white space become one space, and none is left at either end.
    let collapsed = without_controls
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return None;
    }
    Some(collapsed.graphemes(true).take(limit).collect())
}

/// How many characters a person sees in `text`, counted as the Swift app's `String.count`.
pub fn character_count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// The description with each field sanitised, or `None` when nothing in it is left.
pub fn sanitized_description(raw: Option<&SessionDescription>) -> Option<SessionDescription> {
    let raw = raw?;
    let sanitized = SessionDescription {
        title: sanitized_text(raw.title.as_deref(), MAXIMUM_SESSION_TITLE_LENGTH),
        // A directory's own name never contains a separator. ADR-0001 promises the app never
        // receives a path, and this is where that promise is kept rather than merely intended:
        // the field travels beside the payload and skips the redaction entirely, so a sender
        // built from another tree could otherwise put a whole path in it.
        project_name: sanitized_text(raw.project_name.as_deref(), MAXIMUM_SHORT_FIELD_LENGTH)
            .filter(|name| !name.contains('/')),
        git_branch: sanitized_text(raw.git_branch.as_deref(), MAXIMUM_SHORT_FIELD_LENGTH),
    };
    (!sanitized.is_empty()).then_some(sanitized)
}

/// The folder label as it arrived when it has a label's shape, and `None` otherwise.
///
/// The field is only ever compared with labels the app computes itself and is never shown, but
/// anything can write to the channel, so nothing without the shape is kept: `id_` and sixteen
/// lowercase hexadecimal digits.
pub fn sanitized_folder_label(raw: Option<&str>) -> Option<&str> {
    let raw = raw?;
    let digits = raw.strip_prefix("id_")?;
    let has_the_shape = digits.len() == 16
        && digits
            .bytes()
            .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit));
    has_the_shape.then_some(raw)
}

#[cfg(test)]
mod tests {
    use super::is_space_or_line_break;

    /// The whole of `CharacterSet.whitespacesAndNewlines`, every code point it contains on macOS
    /// 27.2, and nothing else.
    #[test]
    fn the_spaces_trimmed_are_foundations() {
        let foundation: Vec<u32> = [
            0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, 0x85, 0xA0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003,
            0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A, 0x200B, 0x2028, 0x2029, 0x202F,
            0x205F, 0x3000,
        ]
        .into();
        let here: Vec<u32> = (0..=0x0010_FFFF_u32)
            .filter_map(char::from_u32)
            .filter(|character| is_space_or_line_break(*character))
            .map(u32::from)
            .collect();
        assert_eq!(here, foundation);
    }
}
